<script lang="ts">
  import { accessibility } from "../../stores/accessibility.svelte.js";

  interface Props {
    text: string;
  }

  let { text }: Props = $props();
</script>

{#if accessibility.showInfoTips}
<span class="inline-flex items-center ml-1">
  <button
    type="button"
    class="w-3.5 h-3.5 rounded-full text-neutral-500/60 hover:text-neutral-200 focus-visible:text-neutral-200 transition-colors inline-flex items-center justify-center text-[10px] leading-none font-medium cursor-help"
    title={text}
    aria-label={text}
    tabindex={0}
  >?</button>
</span>
{/if}

