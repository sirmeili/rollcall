<script lang="ts">
  /** What was shared, shown on a form a share opened as a reminder: the full shared text, or
   * the shared file's name. It is not one of the form's fields and is never sent. */
  let { text }: { text: string } = $props();
</script>

<aside class="shared" role="note" aria-labelledby="shared-label">
  <p class="label" id="shared-label">Shared</p>
  <p class="text">{text}</p>
</aside>

<style>
  .shared {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 12px 14px;
    border: 1px dashed var(--line);
    border-radius: 12px;
    background: var(--chip);
  }

  .text {
    margin: 0;
    font-size: 14px;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
</style>
