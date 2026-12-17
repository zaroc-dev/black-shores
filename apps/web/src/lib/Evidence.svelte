<script lang="ts">
  import LayoutDashboard from '@lucide/svelte/icons/layout-dashboard';
  import Receipt from '@lucide/svelte/icons/receipt';
  import Users from '@lucide/svelte/icons/users';
  import Settings from '@lucide/svelte/icons/settings';
  import type { Issue } from './fixtures';
  import { parseInline, parseMarkdown } from './markdown';

  let {
    issue,
    index,
    snapshot = false,
    annotate,
  }: {
    issue: Issue;
    index: number;
    snapshot?: boolean;
    annotate?: (element: string) => void;
  } = $props();

  const markdownCache = new Map<string, string>();
  let month = $state(false);
  let markdownText = $state('');
  let markdownLoading = $state(false);
  let markdownError = $state('');

  const rev = $derived(issue.revisions[index]);
  const htmlFile = $derived(
    rev?.files?.find((f) => f.mediaType === 'text/html' || f.name.endsWith('.html')),
  );
  const markdownFile = $derived(
    rev?.files?.find((f) => f.mediaType === 'text/markdown' || f.name.endsWith('.md')),
  );
  const markdownBlocks = $derived(markdownText ? parseMarkdown(markdownText) : []);

  $effect(() => {
    const file = markdownFile;
    if (!file) {
      markdownText = '';
      markdownError = '';
      markdownLoading = false;
      return;
    }
    const cached = markdownCache.get(file.url);
    if (cached !== undefined) {
      markdownText = cached;
      markdownError = '';
      markdownLoading = false;
      return;
    }
    let cancelled = false;
    markdownLoading = true;
    markdownError = '';
    fetch(file.url)
      .then(async (res) => {
        if (!res.ok) throw new Error(`Failed to load report (${res.status})`);
        return res.text();
      })
      .then((text) => {
        if (cancelled) return;
        markdownCache.set(file.url, text);
        markdownText = text;
      })
      .catch((err) => {
        if (cancelled) return;
        markdownError = err instanceof Error ? err.message : 'Unable to load Markdown report.';
      })
      .finally(() => {
        if (!cancelled) markdownLoading = false;
      });
    return () => {
      cancelled = true;
    };
  });
</script>

{#snippet inline(text: string)}
  {#each parseInline(text) as run}
    {#if run.kind === 'strong'}<strong>{run.text}</strong>
    {:else if run.kind === 'code'}<code>{run.text}</code>
    {:else}{run.text}{/if}
  {/each}
{/snippet}

<div class="evidence" class:snapshot>
  {#if htmlFile}
    <iframe
      class="html-frame"
      title={`${issue.artifact || issue.title} · v${rev?.number ?? index + 1}`}
      src={htmlFile.url}
      sandbox=""
    ></iframe>
  {:else if markdownFile}
    <div class="paper markdown">
      <small>REPORT · v{rev?.number ?? index + 1}</small>
      {#if markdownLoading}
        <p>Loading report…</p>
      {:else if markdownError}
        <p role="alert">{markdownError}</p>
      {:else if markdownBlocks.length}
        {#each markdownBlocks as block}
          {#if block.type === 'heading'}
            {#if block.level <= 2}
              <h2>{@render inline(block.text)}</h2>
            {:else}
              <h3>{@render inline(block.text)}</h3>
            {/if}
          {:else if block.type === 'paragraph'}
            <p>{@render inline(block.text)}</p>
          {:else if block.type === 'list'}
            <ul>
              {#each block.items as item}
                <li>{@render inline(item)}</li>
              {/each}
            </ul>
          {:else if block.type === 'table'}
            <div class="table-wrap">
              <table>
                <thead>
                  <tr>
                    {#each block.headers as header}
                      <th>{@render inline(header)}</th>
                    {/each}
                  </tr>
                </thead>
                <tbody>
                  {#each block.rows as row}
                    <tr>
                      {#each row as cell}
                        <td>{@render inline(cell)}</td>
                      {/each}
                    </tr>
                  {/each}
                </tbody>
              </table>
            </div>
          {:else if block.type === 'code'}
            <pre>{block.text}</pre>
          {/if}
        {/each}
      {:else}
        <h2>{issue.artifact}</h2>
        <p>{rev?.detail}</p>
      {/if}
    </div>
  {:else if issue.type === 'App'}
    {@const line = month
      ? 'M0 88L18 76L36 79L54 54L72 71L90 63L108 35L126 47L144 78L162 48L180 41L198 28L216 37L234 23L252 16L270 38L288 21L306 25L324 15L342 22L360 10'
      : 'M0 92C34 94 38 44 66 64S92 97 128 55S173 66 204 49S230 11 267 37S320 18 360 12'}
    <div class="dashboard" class:compact={index > 0}>
      <div class="rail">
        <b>◈ {index ? '' : 'Atlas'}</b><span><LayoutDashboard />{index ? '' : 'Overview'}</span><span>
          <Receipt />{index ? '' : 'Sales'}
        </span><span><Users />{index ? '' : 'Customers'}</span><span>
          <Settings />{index ? '' : 'Settings'}
        </span>
      </div>
      <div class="chart">
        <div class="flex items-center gap-2.5">
          <b>Overview</b>
          {#if !snapshot}<button class="ml-auto" onclick={() => (month = !month)}>
              {month ? '30 days' : '7 days'} ↔
            </button>{/if}
        </div>
        <small>Total revenue</small>
        <h2>{month ? '€86,542' : '€21,380'} <small>↗ {month ? '16.4' : '8.2'}%</small></h2>
        <svg viewBox="0 0 360 112" preserveAspectRatio="none" aria-label="Sample revenue">
          <path d="M0 10H360M0 40H360M0 70H360M0 100H360" stroke="#d7dbe5" stroke-dasharray="3 4" />

          <path d={line + 'V112H0Z'} fill="#9398ff35" /><path
            d={line}
            fill="none"
            stroke="#6662d4"
            stroke-width="3"
          />
        </svg>
      </div>
      {#if annotate}
        <div class="picker">
          <button onclick={() => annotate('Sidebar')}>Sidebar</button><button
            onclick={() => annotate('Revenue chart')}
          >
            Revenue chart
          </button>
        </div>
      {/if}
    </div>
  {:else if issue.type === 'Model'}
    <div class="model">
      <svg viewBox="0 0 320 180" aria-label="Cable guide illustration">
        <g stroke="#ffc783" stroke-linejoin="round">
          <path fill="#845328" d="M42 105l129 48 109-66v15l-109 66-129-48z" /><path
            d="M42 105l109-66 129 48-109 66z"
            fill="#df9a4f"
          />
          <path
            d="M90 95V58q0-30 30-17l74 28q22 9 22 32v18l-17-6v-14q0-14-12-19l-66-25q-13-5-13 9v38z"
            fill="#ffcc84"
          />
          <path
            d="M96 42l29-17q11-6 28 1l73 27q24 10 24 32v14l-34 20v-18q0-23-22-32l-74-28q-17-7-24 1"
            fill="#e49848"
          /><path d="M216 101l34-16v14l-34 20z" fill="#a76b37" />
          <ellipse cx="93" cy="111" rx="11" ry="5" fill="#693e22" /><ellipse
            cx="164"
            cy="136"
            rx="11"
            ry="5"
            fill="#693e22"
          />
        </g>
      </svg>
    </div>
  {:else}
    <div class="paper">
      <small>{issue.type === 'Note' ? 'FIELD NOTES' : 'RESEARCH'}　/　0{index + 1}</small>
      <h2>{issue.artifact}</h2>
      <p>{rev?.detail}</p>
      {#if issue.key === 'DAY-8'}
        {#each [['Rice', 'Lidl', '€1.89 / kg'], ['Chicken breast', 'Aldi', '€7.49 / kg'], ['Pepsi Max', 'Rewe', '€0.79 / L']] as item}
          <div class="price flex items-center gap-2.5">
            {item[0]}<span class="ml-auto">{item[1]}</span><b>{item[2]}</b>
          </div>
        {/each}
        <small>Sample leaflets · 14–20 December · Fictional prices</small>
      {/if}
    </div>
  {/if}
</div>

<style>
  .evidence {
    background: #e8ecf5;
    border-radius: 12px;
    overflow: hidden;
    container-type: inline-size;
  }
  .html-frame {
    display: block;
    width: 100%;
    height: 360px;
    border: 0;
    background: #f8f9ff;
  }
  .snapshot .html-frame {
    height: 300px;
    pointer-events: none;
  }
  .dashboard {
    display: flex;
    position: relative;
    color: #272838;
    background: #f8f9ff;
  }
  .rail {
    width: 26%;
    background: #272345;
    color: white;
    padding: 5cqw 3cqw;
    font-size: 3.3cqw;
  }
  .compact .rail {
    width: 12%;
  }

  .rail span {
    margin-top: 1.5cqw;
    display: flex;
    align-items: center;
    font-size: 2.55cqw;
    --icon: 2.9cqw;
    color: #c9c7e4;
    padding: 1.4cqw 1.2cqw;
    gap: 1.25cqw;
  }
  .rail span:first-of-type {
    background: #ffffff18;
    color: #fff;
    border-radius: 1cqw;
    margin-top: 6cqw;
  }
  .picker {
    position: absolute;
    inset: 0;
    display: grid;
    grid-template-columns: 26% auto;
  }
  .compact .picker {
    grid-template-columns: 12% auto;
  }
  .picker button {
    border: 2px solid #306ed5;
    background: #0d3157a8;
    color: white;
    border-radius: 0;
    font-size: 2.7cqw;
  }
  .picker button:hover {
    background: #3562aa9e;
    border-color: #96ebff;
  }
  .compact .picker button:first-child {
    writing-mode: vertical-rl;
  }

  .chart {
    padding: 5cqw;
    flex: 1;
  }
  .chart > div:first-child {
    font-size: 3.1cqw;
    margin-bottom: 5cqw;
  }
  .chart small {
    font-size: 2.4cqw;
    color: #767990;
  }
  .chart h2 {
    font-size: 5.5cqw;
  }
  .chart h2 small {
    color: #148760;
  }
  .chart svg {
    width: 100%;
    height: 25cqw;
    margin-top: 3cqw;
  }
  .chart button {
    font-size: 2.4cqw;
    background: #e6e5f7;
    color: #46448c;
    padding: 1cqw 2cqw;
  }
  .paper {
    background: #f8f7f3;
    color: #333340;
    padding: 7cqw;
    min-height: 62cqw;
    font-size: 3cqw;
  }
  .paper.markdown {
    min-height: 0;
    padding: clamp(18px, 4cqw, 36px);
    font-size: clamp(13px, 2.5cqw, 16px);
  }
  .paper small {
    color: #7763a5;
    letter-spacing: 0.1em;
    font-size: 2.25cqw;
  }
  .paper.markdown small {
    font-size: 11px;
  }
  .paper h2 {
    font:
      500 5.3cqw/1.3 Georgia,
      serif;
    margin: 3cqw 0;
  }
  .paper.markdown h2 {
    font-size: clamp(18px, 4cqw, 26px);
    margin: 12px 0 8px;
  }
  .paper.markdown h3 {
    font-size: clamp(15px, 3cqw, 18px);
    margin: 14px 0 6px;
    color: #2a2a36;
  }
  .paper p {
    color: #5d5e65;
    font-size: 3cqw;
  }
  .paper.markdown p {
    font-size: inherit;
    color: #3f404a;
  }
  .paper.markdown ul {
    margin: 8px 0 12px;
    padding-left: 20px;
    color: #3f404a;
  }
  .paper.markdown li {
    margin: 4px 0;
  }
  .paper.markdown code {
    background: #eceae3;
    padding: 1px 5px;
    border-radius: 4px;
    font-size: 0.9em;
  }
  .paper.markdown .table-wrap {
    overflow-x: auto;
    margin: 12px 0;
  }
  .paper.markdown table {
    width: 100%;
    border-collapse: collapse;
    font-size: 0.92em;
  }
  .paper.markdown th,
  .paper.markdown td {
    text-align: left;
    padding: 7px 10px;
    border-bottom: 1px solid #d5d4ce;
  }
  .paper.markdown th {
    font-weight: 600;
    color: #272733;
  }
  .paper .price {
    border-top: 1px solid #d3d4d7;
    padding: 2cqw 0;
  }
  .model {
    background: radial-gradient(#493322, #19191f);
    display: grid;
    place-items: center;
  }
  .model svg {
    width: 90%;
  }
  .snapshot {
    border-radius: 0;
    overflow-wrap: anywhere;
  }
  .snapshot .paper {
    min-height: 0;
    font-size: clamp(12px, 2.4cqw, 17px);
  }
  .snapshot .paper h2 {
    font-size: clamp(21px, 5cqw, 32px);
  }
  .snapshot .paper p {
    font-size: clamp(14px, 2.6cqw, 18px);
  }
  .snapshot .paper small {
    font-size: clamp(10px, 2cqw, 13px);
  }
  .snapshot .paper .price {
    flex-wrap: wrap;
  }
  .snapshot .model svg {
    width: 100%;
  }
</style>
