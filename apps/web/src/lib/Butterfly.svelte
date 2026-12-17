<script lang="ts">
  const id = $props.id();
  let { mini = false }: { mini?: boolean } = $props();
</script>

<svg class:mini viewBox={mini ? '72 15 176 135' : '0 0 320 166'} aria-hidden="true">
  <defs>
    <linearGradient id={id + 'glass'} x1="0" x2=".82" y1="0" y2="1">
      <stop stop-color="#f2ffff" /><stop offset=".25" stop-color="#93ddff" /><stop
        offset=".59"
        stop-color="#4199f3"
      /><stop offset="1" stop-color="#283d97" />
    </linearGradient>
    <linearGradient id={id + 'ice'} x1=".2" y1="1" x2=".9" y2="0">
      <stop stop-color="#417bff" /><stop offset=".58" stop-color="#82deff" /><stop
        offset="1"
        stop-color="#fff"
      />
    </linearGradient>
    <g id={id + 'wing'}>
      <path
        d="M159 91C148 54 116 38 85 29Q90 72 114 86L150 96Z"
        fill={'url(#' + id + 'glass)'}
        stroke="#81d3ff"
        stroke-width=".6"
      />
      <path d="M85 29L125 76L156 91L129 55Z" fill="#acf1ff" />
      <path d="M85 29L125 76L107 82Z" fill="#469de8" />
      <path d="M85 29Q99 63 107 82L95 65Z" fill="#94d5ff" />
      <path d="M85 29L143 74L130 54Z" fill="#e1fcff" />
      <path d="M85 29L129 55L143 60Q129 43 85 29Z" fill="#5bbfff" />
      <path d="M107 82L125 76L158 93L131 89Z" fill="#316adc" />
      <path d="M143 60L129 55L157 89Z" fill="#3c70d8" />
      <path d="M158 94L119 89L109 121L133 116L125 143L149 112Z" fill={'url(#' + id + 'ice)'} />
      <path d="M158 94L119 89L124 103Z" fill="#3956ae" />
      <path d="M158 94L124 103L109 121Z" fill="#76ccff" />
      <path d="M109 121L133 116L158 94Z" fill="#356cc7" />
      <path d="M158 94L125 143L149 112Z" fill="#83d6ff" />
      <path d="M119 89L109 121L124 103Z" fill="#c4f4ff" />
      <path d="M140 112L125 143L133 116Z" fill="#2f5699" />
      <path
        d="M87 31L125 76L157 92M107 82L125 76M110 120L157 94M158 86Q152 55 139 49M158 88Q151 52 85 29"
        fill="none"
        stroke="#d7faff"
        stroke-width=".8"
      />
      <path d="M97 84L83 75L92 87ZM107 103L96 113L104 97Z" fill="#76beff" />
    </g>
    <path id={id + 'glint'} d="M0 -9Q1 -1 7 0Q1 1 0 9Q-1 1 -7 0Q-1 -1 0 -9" fill="#d9faff" />
  </defs>
  {#if !mini}
    <g stroke="#86c8ff" fill="none" stroke-width=".65">
      <ellipse cx="160" cy="88" rx="119" ry="31" opacity=".36" transform="rotate(-16 160 88)" />
      <ellipse cx="160" cy="88" rx="121" ry="30" opacity=".15" transform="rotate(13 160 88)" />
      <circle cx="160" cy="86" r="73" stroke-dasharray="1 5" opacity=".58" />
      <circle cx="160" cy="86" r="65" opacity=".14" />
    </g>
    {#each Array(48) as _, i}
      <circle
        cx={12 + ((i * 83) % 296)}
        cy={23 + ((i * i * 31) % 117)}
        r={(i % 4) * 0.28 + 0.3}
        fill="#b3ebff"
        opacity={0.2 + (0.65 * (i % 7)) / 7}
      />
    {/each}
    <use href={'#' + id + 'glint'} x="160" y="13" /><use
      href={'#' + id + 'glint'}
      transform="translate(53 82) scale(.7)"
    /><use href={'#' + id + 'glint'} transform="translate(253 106) scale(.78)" /><use
      href={'#' + id + 'glint'}
      transform="translate(214 30) scale(.45)"
    />
  {/if}
  <g class="wings">
    <use href={'#' + id + 'wing'} /><use
      href={'#' + id + 'wing'}
      transform="translate(320 0) scale(-1 1)"
    />
  </g>
  <path d="M160 66L163 91L160 115L157 91Z" fill="#d6faff" />
</svg>

<style>
  svg {
    width: 286px;
    height: auto;
    display: block;
    margin: auto;
    overflow: visible;
  }
  .wings {
    filter: drop-shadow(0 0 8px #48b8ff65) drop-shadow(0 0 30px #227df250);
  }
  .mini {
    width: 34px;
    margin: 0;
  }

  @media (prefers-reduced-motion: no-preference) {
    svg:not(.mini) {
      animation: drift 7s ease-in-out infinite;
    }
    @keyframes drift {
      0%,
      100% {
        translate: 0 0;
      }
      50% {
        translate: 0 -4px;
      }
    }
  }
</style>
