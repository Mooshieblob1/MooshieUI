<script lang="ts">
  interface Props {
    size?: string;
    class?: string;
  }

  let { size = "h-4 w-4", class: className = "" }: Props = $props();
</script>

<svg
  class="{size} motion-safe:animate-spin shrink-0 {className}"
  viewBox="0 0 24 24"
  fill="none"
  stroke="currentColor"
  stroke-width="2.5"
  aria-hidden="true"
>
  <path d="M21 12a9 9 0 1 1-6.22-8.56" stroke-linecap="round" />
</svg>
