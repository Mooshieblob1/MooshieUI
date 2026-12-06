<script lang="ts">
  import ExtraPromptBoxItem from "./ExtraPromptBoxItem.svelte";
  import { generation } from "../../stores/generation.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";

  interface Props {
    side: "positive" | "negative";
  }

  let { side }: Props = $props();

  let boxes = $derived(
    side === "positive" ? generation.extraPositiveBoxes : generation.extraNegativeBoxes,
  );

  function addBox() {
    if (side === "positive") generation.addPositiveBox();
    else generation.addNegativeBox();
  }
</script>

{#each boxes as box, i (box.id)}
  <ExtraPromptBoxItem
    id={box.id}
    name={box.name}
    content={box.content}
    index={i + 1}
    {side}
  />
{/each}

<button
  type="button"
  onclick={addBox}
  class="mt-1 inline-flex items-center gap-1 rounded-md px-1.5 py-0.5 text-[11px] text-neutral-500 transition-colors hover:bg-neutral-800 hover:text-neutral-200"
>
  <span class="text-sm leading-none">+</span>
  {locale.t("generation.prompts.extra_box_add")}
</button>
