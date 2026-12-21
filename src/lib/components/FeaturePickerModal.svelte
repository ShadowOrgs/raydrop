<script lang="ts">
  import {
    RAYDROP_FEATURES,
    FEATURE_PRESETS,
    enabledFeatures,
    featuresConfigured,
    featurePickerOpen,
    saveEnabledFeatures,
    type FeatureCategory,
  } from "../stores/features";
  import { activeMainTab, type MainTab } from "../stores/state";
  import {
    SlidersHorizontal,
    Check,
    X,
    Sparkles,
    Zap,
    Bot,
    Terminal,
    StickyNote,
  } from "lucide-svelte";

  let draftIds: MainTab[] = [];
  let wasOpen = false;

  $: if ($featurePickerOpen && !wasOpen) {
    draftIds = [...$enabledFeatures];
    wasOpen = true;
  } else if (!$featurePickerOpen) {
    wasOpen = false;
  }

  const CATEGORIES: { id: FeatureCategory; label: string; icon: any }[] = [
    { id: "core", label: "Core P2P & Sharing", icon: Zap },
    { id: "productivity", label: "Productivity & Media", icon: StickyNote },
    { id: "ai", label: "AI, Agents & Bots", icon: Bot },
    { id: "devtools", label: "Developer Tools", icon: Terminal },
  ];

  function toggleFeature(id: MainTab) {
    if (draftIds.includes(id)) {
      if (draftIds.length <= 1) return;
      draftIds = draftIds.filter((x) => x !== id);
    } else {
      draftIds = [...draftIds, id];
    }
  }

  function applyPreset(ids: MainTab[]) {
    draftIds = [...ids];
  }

  function handleSave() {
    if (draftIds.length === 0) return;
    saveEnabledFeatures(draftIds);
    // If active tab is now disabled, jump to the first enabled feature
    const current = $activeMainTab;
    const isLanAlias = current === "devices" || current === "contacts";
    const stillVisible =
      current === "home" ||
      (isLanAlias ? draftIds.includes("lan") : draftIds.includes(current));
    if (!stillVisible) {
      activeMainTab.set(draftIds[0]);
    }
  }

  function handleClose() {
    if (!$featuresConfigured) {
      // First-time user closing without explicit save keeps defaults & marks configured
      saveEnabledFeatures(draftIds.length > 0 ? draftIds : $enabledFeatures);
    } else {
      featurePickerOpen.set(false);
    }
  }
</script>

{#if $featurePickerOpen}
  <!-- svelte-ignore a11y-click-events-have-key-events -->
  <!-- svelte-ignore a11y-no-static-element-interactions -->
  <div
    class="fixed inset-0 z-50 bg-slate-950/80 backdrop-blur-md flex items-center justify-center p-4"
    on:click|self={handleClose}
  >
    <div
      class="w-full max-w-3xl bg-slate-900 border border-cyan-500/30 rounded-2xl shadow-2xl flex flex-col max-h-[90vh] overflow-hidden"
    >
      <!-- Header -->
      <div class="flex items-center justify-between px-5 py-4 border-b border-slate-800 shrink-0">
        <div class="flex items-center gap-3">
          <div class="w-10 h-10 rounded-xl bg-gradient-to-br from-cyan-500/20 to-indigo-500/20 border border-cyan-500/40 flex items-center justify-center text-cyan-300">
            <SlidersHorizontal class="w-5 h-5" />
          </div>
          <div>
            <h2 class="text-base font-bold text-white flex items-center gap-2">
              <span>{$featuresConfigured ? "Customize Features & Menus" : "Welcome to Raydrop — Choose Your Features"}</span>
            </h2>
            <p class="text-xs text-slate-400 mt-0.5">
              Pilih fitur yang Anda butuhkan agar menu lebih ringkas dan aplikasi tetap ringan. Pengaturan ini bisa diubah kapan saja dari tombol di header.
            </p>
          </div>
        </div>
        <button
          type="button"
          on:click={handleClose}
          class="p-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-400 hover:text-white transition cursor-pointer"
          title="Close"
        >
          <X class="w-4 h-4" />
        </button>
      </div>

      <!-- Quick Presets -->
      <div class="px-5 py-3 bg-slate-950/50 border-b border-slate-800/80 shrink-0">
        <div class="flex items-center justify-between mb-2">
          <span class="text-[11px] font-semibold uppercase tracking-wider text-slate-400 flex items-center gap-1.5">
            <Sparkles class="w-3.5 h-3.5 text-cyan-400" />
            <span>Quick Presets</span>
          </span>
          <span class="text-[11px] font-mono text-cyan-300">
            {draftIds.length} / {RAYDROP_FEATURES.length} aktif
          </span>
        </div>
        <div class="grid grid-cols-2 sm:grid-cols-5 gap-2">
          {#each FEATURE_PRESETS as preset}
            {@const isMatch =
              preset.features.length === draftIds.length &&
              preset.features.every((id) => draftIds.includes(id))}
            <button
              type="button"
              on:click={() => applyPreset(preset.features)}
              class="p-2.5 rounded-xl border text-left transition cursor-pointer {isMatch
                ? 'bg-cyan-500/15 border-cyan-500/50 text-white'
                : 'bg-slate-900/70 border-slate-800 hover:border-slate-700 text-slate-300'}"
            >
              <div class="text-xs font-bold truncate">{preset.name}</div>
              <div class="text-[10px] text-slate-400 mt-0.5 line-clamp-2 leading-tight">{preset.subtitle}</div>
            </button>
          {/each}
        </div>
      </div>

      <!-- Feature Checkboxes by Category -->
      <div class="flex-1 overflow-y-auto p-5 space-y-5">
        {#each CATEGORIES as cat}
          {@const items = RAYDROP_FEATURES.filter((f) => f.category === cat.id)}
          <div class="space-y-2">
            <div class="flex items-center justify-between">
              <div class="flex items-center gap-1.5 text-xs font-bold text-slate-200">
                <svelte:component this={cat.icon} class="w-3.5 h-3.5 text-cyan-400" />
                <span>{cat.label}</span>
              </div>
              <button
                type="button"
                on:click={() => {
                  const catIds = items.map((i) => i.id);
                  const allSelected = catIds.every((id) => draftIds.includes(id));
                  if (allSelected) {
                    const remaining = draftIds.filter((id) => !catIds.includes(id));
                    if (remaining.length > 0) draftIds = remaining;
                  } else {
                    draftIds = Array.from(new Set([...draftIds, ...catIds]));
                  }
                }}
                class="text-[11px] text-cyan-400 hover:text-cyan-300 cursor-pointer"
              >
                {items.every((i) => draftIds.includes(i.id)) ? "Unselect group" : "Select group"}
              </button>
            </div>
            <div class="grid grid-cols-1 sm:grid-cols-2 gap-2">
              {#each items as feat}
                {@const checked = draftIds.includes(feat.id)}
                <button
                  type="button"
                  on:click={() => toggleFeature(feat.id)}
                  class="p-3 rounded-xl border text-left flex items-start gap-3 transition cursor-pointer {checked
                    ? 'bg-cyan-500/10 border-cyan-500/40'
                    : 'bg-slate-950/60 border-slate-800/90 hover:border-slate-700 opacity-75'}"
                >
                  <div
                    class="w-5 h-5 rounded-md border flex items-center justify-center shrink-0 mt-0.5 transition {checked
                      ? 'bg-cyan-500 border-cyan-400 text-slate-950'
                      : 'bg-slate-900 border-slate-700 text-transparent'}"
                  >
                    <Check class="w-3.5 h-3.5 stroke-[3]" />
                  </div>
                  <div class="min-w-0">
                    <div class="text-xs font-bold text-white">{feat.label}</div>
                    <div class="text-[11px] text-slate-400 mt-0.5 leading-snug">{feat.description}</div>
                  </div>
                </button>
              {/each}
            </div>
          </div>
        {/each}
      </div>

      <!-- Footer -->
      <div class="flex items-center justify-between px-5 py-3.5 border-t border-slate-800 bg-slate-950/60 shrink-0">
        <span class="text-[11px] text-slate-400">
          Minimal 1 fitur harus aktif. Fitur nonaktif tidak dimuat ke memori.
        </span>
        <div class="flex items-center gap-2">
          {#if $featuresConfigured}
            <button
              type="button"
              on:click={handleClose}
              class="px-4 py-2 rounded-xl bg-slate-800 hover:bg-slate-700 text-slate-300 text-xs font-semibold cursor-pointer"
            >
              Cancel
            </button>
          {/if}
          <button
            type="button"
            on:click={handleSave}
            disabled={draftIds.length === 0}
            class="px-5 py-2 rounded-xl bg-gradient-to-r from-cyan-500 to-indigo-600 hover:from-cyan-400 hover:to-indigo-500 text-slate-950 font-bold text-xs shadow-lg shadow-cyan-500/20 disabled:opacity-50 cursor-pointer"
          >
            Simpan &amp; Terapkan ({draftIds.length})
          </button>
        </div>
      </div>
    </div>
  </div>
{/if}
