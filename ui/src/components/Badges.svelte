<script lang="ts">
  interface Props {
    items: string[];
  }

  let { items }: Props = $props();
</script>

{#if items.length > 0}
  <div class="badges">
    {#each items as badge (badge)}
      <span class="badge">{badge}</span>
    {/each}
  </div>
{/if}

<style>
  .badges {
    display: inline-flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }

  .badge {
    display: inline-flex;
    align-items: center;
    padding: 2px 7px;
    border-radius: var(--radius-badge);
    border: 1px solid rgba(244, 241, 250, 0.22);
    background: rgba(244, 241, 250, 0.06);
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.04em;
    color: var(--text-secondary);
    line-height: 1.4;
  }
</style>
