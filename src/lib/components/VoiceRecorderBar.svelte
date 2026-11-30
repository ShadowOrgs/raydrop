<script lang="ts">
  import { createEventDispatcher } from "svelte";
  import { Loader2, Mic, Pause, Send, Trash2 } from "lucide-svelte";

  export let durationSecs: number = 0;
  export let levels: number[] = [];
  export let paused: boolean = false;
  export let sending: boolean = false;

  const dispatch = createEventDispatcher<{
    cancel: void;
    togglePause: void;
    send: void;
  }>();

  function formatDuration(sec: number): string {
    const m = Math.floor(sec / 60);
    const s = sec % 60;
    return `${m}:${s < 10 ? "0" : ""}${s}`;
  }
</script>

<div
  class="flex items-center gap-2.5 sm:gap-3 px-2.5 py-2 bg-slate-900/95 border border-emerald-500/35 rounded-full shadow-xl shadow-black/40"
>
  <!-- Cancel / Discard -->
  <button
    type="button"
    disabled={sending}
    on:click={() => dispatch("cancel")}
    title="Cancel voice recording"
    class="w-9 h-9 rounded-full border border-emerald-500/50 bg-slate-950/80 hover:bg-rose-500/15 hover:border-rose-400 text-slate-200 hover:text-rose-400 flex items-center justify-center transition shrink-0 cursor-pointer disabled:opacity-50"
  >
    <Trash2 class="w-4 h-4" />
  </button>

  <!-- Recording indicator + timer -->
  <div class="flex items-center gap-2 shrink-0">
    <span class="relative flex h-2.5 w-2.5">
      {#if !paused}
        <span
          class="animate-ping absolute inline-flex h-full w-full rounded-full bg-rose-400 opacity-75"
        ></span>
      {/if}
      <span
        class="relative inline-flex rounded-full h-2.5 w-2.5 {paused
          ? 'bg-amber-400'
          : 'bg-rose-500'}"
      ></span>
    </span>
    <span class="text-xs sm:text-sm font-mono font-semibold text-white tabular-nums min-w-[36px]">
      {formatDuration(durationSecs)}
    </span>
  </div>

  <!-- Live Scrolling Audio Waveform -->
  <div
    class="flex-1 min-w-0 h-8 flex items-center justify-end gap-[3px] overflow-hidden px-1"
    aria-label="Voice waveform"
  >
    {#each levels as lvl, i (i)}
      {@const clamped = Math.max(0.08, Math.min(1, lvl))}
      {@const heightPx = Math.round(3 + clamped * 23)}
      <span
        class="w-[3px] rounded-full shrink-0 transition-[height,background-color] duration-75 {paused
          ? 'bg-slate-500/70'
          : clamped > 0.22
            ? 'bg-slate-100'
            : 'bg-slate-400/70'}"
        style="height: {heightPx}px"
      ></span>
    {/each}
  </div>

  <!-- Pause / Resume -->
  <button
    type="button"
    disabled={sending}
    on:click={() => dispatch("togglePause")}
    title={paused ? "Resume recording" : "Pause recording"}
    class="w-8 h-8 rounded-full hover:bg-white/10 text-rose-400 hover:text-rose-300 flex items-center justify-center transition shrink-0 cursor-pointer disabled:opacity-50"
  >
    {#if paused}
      <Mic class="w-4 h-4" />
    {:else}
      <Pause class="w-4 h-4 fill-current" />
    {/if}
  </button>

  <!-- Send -->
  <button
    type="button"
    disabled={sending}
    on:click={() => dispatch("send")}
    title="Send voice message"
    class="w-9 h-9 rounded-full bg-emerald-500 hover:bg-emerald-400 disabled:opacity-50 text-slate-950 flex items-center justify-center shadow-md shadow-emerald-500/30 transition active:scale-95 shrink-0 cursor-pointer"
  >
    {#if sending}
      <Loader2 class="w-4 h-4 animate-spin" />
    {:else}
      <Send class="w-4 h-4" />
    {/if}
  </button>
</div>
