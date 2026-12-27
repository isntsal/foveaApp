<script lang="ts">
  let { className = "brand-mark" }: { className?: string } = $props();
</script>

<svg
  class={className}
  viewBox="0 0 24 24"
  fill="none"
  xmlns="http://www.w3.org/2000/svg"
  aria-hidden="true"
>
  <path
    d="M2.5 12C5.2 6.8 8.6 4.8 12 4.8C15.4 4.8 18.8 6.8 21.5 12C18.8 17.2 15.4 19.2 12 19.2C8.6 19.2 5.2 17.2 2.5 12Z"
    stroke="currentColor"
    stroke-width="2.2"
    stroke-linejoin="round"
  />
  <circle cx="12" cy="12" r="3.6" fill="var(--accent)" />
</svg>
