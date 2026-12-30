<!-- one component without runes has the whole app carry the legacy mode of Svelte -->
<svelte:options runes />

<script lang="ts"></script>

<!-- what is behind the words of live television sinks into the screen's own dark under them and at its foot -->
<div class="fall"></div>

<style>
  .fall {
    --head: linear-gradient(180deg, rgb(var(--ink) / 0.7), rgb(var(--ink) / 0.4) 15%, transparent 28%);
    position: absolute;
    inset: 0;
    background:
      var(--head),
      linear-gradient(90deg, rgb(var(--ink)) 18%, rgb(var(--ink) / 0.72) 34%, transparent 66%),
      linear-gradient(0deg, rgb(var(--ink)) 18%, rgb(var(--ink) / 0.86) 34%, transparent 62%);
  }

  /* as dark down to the tabs, over a picture that is nearly all behind them */
  @media (max-width: 900px) {
    .fall {
      --head: linear-gradient(180deg, rgb(var(--ink) / 0.7) 12rem, transparent 26rem);
    }
  }

  /* upright, the picture is the head of the page and the words stand at its foot */
  @media (max-width: 900px) and (orientation: portrait) {
    .fall {
      background: var(--head), linear-gradient(0deg, rgb(var(--ink)) 1%, rgb(var(--ink) / 0.7) 30%, transparent 70%);
    }
  }
</style>
