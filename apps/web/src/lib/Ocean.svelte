<script lang="ts">
  function y(t: number, n: number) {
    return (
      94 +
      Math.sin(7 * t - 1.6 + n * 0.065) * 35 +
      Math.sin(13 * t - 1.2 - n * 0.027) * 21 +
      Math.sin(25 * t + n * 0.087) * 6 +
      n * 2.15
    );
  }
  function line(n: number) {
    return Array.from(
      { length: 201 },
      (_, i) => (i ? 'L' : 'M') + i * 7.2 + ' ' + y(i / 200, n).toFixed(2),
    ).join('');
  }
</script>

<svg viewBox="0 0 1440 240" preserveAspectRatio="none" aria-hidden="true">
  <defs>
    <linearGradient id="tide">
      <stop stop-color="#388cff" /><stop offset=".13" stop-color="#84dbff" /><stop
        offset=".3"
        stop-color="#317fdd"
      /><stop offset=".5" stop-color="#305499" /><stop offset=".74" stop-color="#478ddf" /><stop
        offset=".9"
        stop-color="#78ceff"
      /><stop offset="1" stop-color="#347fee" />
    </linearGradient>
  </defs>
  {#each Array(53) as _, i}
    <path
      d={line(i)}
      stroke="url(#tide)"
      fill="none"
      stroke-width={i % 8 === 0 ? 0.85 : 0.6}
      opacity={0.12 + 0.32 * Math.pow(Math.sin(i * 0.18 + 1.6), 6)}
    />
  {/each}
  {#each Array(240) as _, i}
    {@const t = ((i * 347) % 1440) / 1440}
    <circle
      cx={t * 1440}
      cy={y(t, i % 39) - (i % 5 === 0 ? i % 86 : 0)}
      r={0.35 + (i % 7) * 0.13}
      fill="#89dcff"
      opacity={0.13 + (i % 8) * 0.065}
    />
  {/each}
</svg>

<style>
  svg {
    position: absolute;
    bottom: 0;
    left: 0;
    width: 100%;
    height: clamp(124px, 23vh, 320px);
    pointer-events: none;
    mask-image: linear-gradient(transparent, #000 22%, #000 60%, transparent);
    opacity: 0.84;
  }

  @media (prefers-reduced-motion: no-preference) {
    svg {
      width: 106%;
      left: -3%;
      animation: tide 16s ease-in-out infinite alternate;
    }
    @keyframes tide {
      from {
        translate: -2% 0;
      }
      to {
        translate: 2% 4px;
      }
    }
  }
</style>
