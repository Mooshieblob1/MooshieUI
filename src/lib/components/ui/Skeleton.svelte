<script lang="ts">
  interface Props {
    class?: string;
  }

  let { class: className = "" }: Props = $props();
</script>

<div class="rounded bg-neutral-800 motion-safe:animate-pulse {className}" aria-hidden="true"></div>
