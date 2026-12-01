<script lang="ts">
  /** The request's filament: a row for each of the model file's model filaments, the other
   * choices in order, each with a note, and a search to add in-stock products or catalog
   * colors no one has in stock, to a row or as another choice. */
  import type { ModelFilament } from "#lib/api/requests.ts";
  import FindInStore from "#lib/components/catalog/FindInStore.svelte";
  import HexRing from "#lib/components/catalog/HexRing.svelte";
  import ModelFilamentRows from "#lib/components/requests/ModelFilamentRows.svelte";
  import { CHOICES_MAX, NOTE_MAX } from "#lib/requests/form.ts";
  import { chooseFor, unassigned } from "#lib/requests/assignments.ts";
  import { filamentName } from "#lib/requests/model-details.ts";
  import {
    chosenSub,
    searchOptions,
    type Chosen,
    type FilamentOption,
    type PickerOptions,
  } from "#lib/requests/picker.ts";
  import "#lib/requests/requests.css";

  interface Props {
    choices: Chosen[];
    options: PickerOptions;
    /** The form's problem with the choices, once it has been checked. */
    problem: string | null;
    /** Why the picker has nothing to offer (it failed to load). */
    failure?: string | null;
    /** The model file's model filaments, each to have one choice assigned to it. */
    filaments?: ModelFilament[];
  }

  let { choices = $bindable(), options, problem, failure = null, filaments = [] }: Props = $props();

  let query = $state("");
  let said = $state("");
  // The model filament the search is choosing for; null: it adds another choice.
  let target = $state<number | null>(null);
  let search = $state<HTMLInputElement>();
  const found = $derived(searchOptions(options, query));
  // The choices assigned to no model filament, with their places in the list.
  const others = $derived(unassigned(choices));
  const chosenKeys = $derived(new Set(others.map(({ choice }) => choice.key)));
  const full = $derived(choices.length >= CHOICES_MAX);
  const shownTarget = $derived(
    target !== null && filaments.some((f) => f.number === target) ? target : null,
  );

  function add(option: FilamentOption): void {
    ({ choices, said } = chooseFor(choices, option, shownTarget));
    target = null;
  }

  function searchFor(number: number): void {
    target = number;
    search?.focus();
  }

  /** Move one of the other choices from place `from` to place `to` among them. */
  function move(from: number, to: number): void {
    const next = [...choices];
    const [moved] = next.splice(others[from].at, 1);
    next.splice(others[to].at, 0, moved);
    choices = next;
    said = `${moved.name} is now choice ${to + 1}.`;
  }

  function remove(at: number): void {
    said = `Removed ${choices[at].name}.`;
    choices = choices.filter((_, i) => i !== at);
  }
</script>

{#snippet icon(path: string)}
  <svg
    width="16"
    height="16"
    viewBox="0 0 24 24"
    fill="none"
    stroke="currentColor"
    stroke-width="2.4"
    aria-hidden="true"><path d={path}></path></svg
  >
{/snippet}

{#snippet result(option: FilamentOption)}
  {@const added = shownTarget === null && chosenKeys.has(option.key)}
  <li>
    <button
      type="button"
      class="res"
      disabled={added || full}
      aria-label={shownTarget === null
        ? `${added ? "Added" : "Add"} ${option.name}`
        : `Use ${option.name} for ${filamentName(shownTarget)}`}
      onclick={() => add(option)}
    >
      <HexRing hexes={option.hexes} />
      <span class="cinfo">
        <span class="cname">{option.name}</span>
        <span class="csub">{chosenSub(option, 2)}</span>
        {#if option.onOrder}<span class="csub onorder">{option.onOrder} on order</span>{/if}
      </span>
      <span class="add">
        {#if added}Added{:else}{@render icon("M12 5v14M5 12h14")}Add{/if}
      </span>
    </button>
  </li>
{/snippet}

{#if filaments.length}
  <ModelFilamentRows
    {filaments}
    bind:choices
    {options}
    {full}
    target={shownTarget}
    onsearch={searchFor}
    onsay={(words) => (said = words)}
  />
  <h3 class="others">Other filament <span class="opt">(optional)</span></h3>
{/if}
<ol
  class="choices"
  aria-label={filaments.length ? "Other filament choices, in order" : "Filament choices, in order"}
>
  {#each others as { choice, at }, i (`${choice.key}:${at}`)}
    <li class="choice editable">
      <span class="ord" aria-hidden="true">{i + 1}</span>
      <HexRing hexes={choice.hexes} />
      <span class="cinfo">
        <span class="cname"><span class="sr-only">Choice {i + 1}:</span> {choice.name}</span>
        <span class="csub"
          ><span class="kind {choice.kind === 'product' ? 'own' : 'cat'}"
            >{choice.kind === "product" ? "Owned" : "Catalog"}</span
          >
          {chosenSub(choice)}</span
        >
        {#if choice.kind === "catalog_color" && !choice.gone}
          <FindInStore href={choice.storeHref} />
        {/if}
      </span>
      <input
        type="text"
        maxlength={NOTE_MAX}
        placeholder="Note, like main body"
        aria-label="Note for {choice.name}"
        bind:value={choices[at].note}
      />
      <span class="cacts">
        <button
          type="button"
          aria-label="Move {choice.name} up"
          disabled={i === 0}
          onclick={() => move(i, i - 1)}>{@render icon("M12 19V5M5 12l7-7 7 7")}</button
        >
        <button
          type="button"
          aria-label="Move {choice.name} down"
          disabled={i === others.length - 1}
          onclick={() => move(i, i + 1)}>{@render icon("M12 5v14M5 12l7 7 7-7")}</button
        >
        <button type="button" aria-label="Remove {choice.name}" onclick={() => remove(at)}
          >{@render icon("M6 6l12 12M18 6 6 18")}</button
        >
      </span>
    </li>
  {:else}
    {#if filaments.length}
      <li class="nochoice">None. Search below to add filament the model file doesn't name.</li>
    {:else}
      <li class="nochoice" class:bad={!!problem}>No filament yet. Search below to add one.</li>
    {/if}
  {/each}
</ol>
{#if problem}<p class="ferr">{problem}</p>{/if}

<div class="picker">
  <label class="flabel" for="req-filament">Add filament</label>
  {#if shownTarget !== null}
    <p class="target">
      Choosing for {filamentName(shownTarget)}.
      <button type="button" class="link" onclick={() => (target = null)}
        >Add another choice instead</button
      >
    </p>
  {/if}
  <input
    id="req-filament"
    bind:this={search}
    type="search"
    placeholder="Search your products and catalog colors"
    autocomplete="off"
    aria-describedby="req-filament-count"
    bind:value={query}
  />
  {#if failure}
    <p class="ferr">{failure}</p>
  {:else}
    <p class="rcount" id="req-filament-count" role="status">
      {full ? `A request can have up to ${CHOICES_MAX} filaments.` : found.summary}
    </p>
  {/if}
  {#if found.products.length || found.colors.length}
    <div class="results">
      {#if found.products.length}
        <p class="rgroup">Your products · in stock</p>
        <ul class="rlist">
          {#each found.products as option (option.key)}{@render result(option)}{/each}
        </ul>
      {/if}
      {#if found.colors.length}
        <p class="rgroup">Catalog colors · not in stock</p>
        <ul class="rlist">
          {#each found.colors as option (option.key)}{@render result(option)}{/each}
        </ul>
      {/if}
    </div>
  {/if}
  <p class="sr-only" role="status">{said}</p>
</div>

<style>
  .choice.editable {
    grid-template-columns: 28px 30px minmax(0, 1fr) 220px auto;
  }

  .choice input {
    min-height: 40px;
    font-size: 14px;
  }

  .others {
    margin: 8px 0 0;
    font-size: 15px;
  }

  .opt {
    font-weight: 400;
    color: var(--muted);
  }

  .target {
    margin: 0;
    font-size: 14px;
  }

  .link {
    border: 0;
    background: none;
    padding: 0;
    min-height: 0;
    color: var(--accent);
    text-decoration: underline;
    font-weight: 600;
  }

  .cacts {
    display: flex;
    gap: 4px;
  }

  .cacts button {
    width: 40px;
    min-height: 40px;
    padding: 0;
  }

  .nochoice {
    margin: 0;
    padding: 14px;
    border: 1px dashed var(--line);
    border-radius: 12px;
    color: var(--muted);
    font-size: 14px;
    text-align: center;
  }

  .nochoice.bad {
    border-color: var(--danger);
    color: var(--danger);
    font-weight: 600;
  }

  .picker {
    display: flex;
    flex-direction: column;
    gap: 8px;
    border-top: 1px solid var(--line);
    padding-top: 16px;
  }

  .flabel {
    font-weight: 600;
    font-size: 14px;
  }

  .rcount {
    margin: 0;
    font-size: 13px;
    color: var(--muted);
  }

  .results {
    border: 1px solid var(--line);
    border-radius: 12px;
    overflow: hidden;
  }

  .rgroup {
    margin: 0;
    padding: 8px 14px;
    font-size: 12px;
    font-weight: 700;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--muted);
    background: var(--bg);
    border-bottom: 1px solid var(--line);
  }

  .rlist {
    list-style: none;
    margin: 0;
    padding: 0;
  }

  .rlist li + li,
  .rlist + .rgroup {
    border-top: 1px solid var(--line);
  }

  .res {
    width: 100%;
    border: 0;
    border-radius: 0;
    background: transparent;
    display: grid;
    grid-template-columns: 30px minmax(0, 1fr) auto;
    gap: 12px;
    align-items: center;
    justify-items: start;
    text-align: left;
    font-weight: 400;
    padding: 8px 14px;
    min-height: 56px;
  }

  .res:hover:not(:disabled) {
    background: var(--bg);
  }

  .res:disabled {
    opacity: 1;
    cursor: default;
  }

  .onorder {
    color: var(--text);
    font-weight: 600;
  }

  .add {
    justify-self: end;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-weight: 600;
    font-size: 14px;
    color: var(--accent);
  }

  .res:disabled .add {
    color: var(--muted);
  }

  @media (max-width: 600px) {
    .choice.editable {
      grid-template-columns: 28px 30px minmax(0, 1fr);
    }
  }
</style>
