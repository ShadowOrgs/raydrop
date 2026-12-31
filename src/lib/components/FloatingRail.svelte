<script lang="ts">
  import {
    Zap,
    MessageSquare,
    Video,
    Monitor,
    Wifi,
    Laptop,
    Users,
    Activity,
    ClipboardList,
    StickyNote,
    Wand2,
    Settings,
    LogIn,
    User,
  } from "lucide-svelte";
  import {
    activeMainTab,
    appSettings,
    cloudContacts,
    cloudMyDevices,
    settingsModalOpen,
    authModalOpen,
    type MainTab,
  } from "../stores/state";
  import { totalUnreadCount } from "../stores/chat";
  import { lanContacts } from "../stores/contacts";
  import { activeTransfers } from "../stores/transfers";

  interface RailItem {
    id: MainTab;
    label: string;
    icon: any;
  }

  const RAIL_ITEMS: RailItem[] = [
    { id: "dashboard", label: "Dashboard", icon: Activity },
    { id: "transfers", label: "File Transfers", icon: Zap },
    { id: "chat", label: "Messages", icon: MessageSquare },
    { id: "meeting", label: "Online Meeting", icon: Video },
    { id: "remote", label: "Remote Desktop", icon: Monitor },
    { id: "lan", label: "LAN Radar", icon: Wifi },
    { id: "devices", label: "My Devices", icon: Laptop },
    { id: "contacts", label: "Contacts", icon: Users },
    { id: "clipboard", label: "Copy History", icon: ClipboardList },
    { id: "notes", label: "Notes & Lists", icon: StickyNote },
    { id: "converter", label: "File Converter", icon: Wand2 },
  ];

  function getBadgeCount(
    id: MainTab,
    transfersCount: number,
    unreadCount: number,
    lanCount: number,
    devicesCount: number,
    contactsCount: number,
  ): number {
    if (id === "transfers") return transfersCount;
    if (id === "chat") return unreadCount;
    if (id === "lan") return lanCount;
    if (id === "devices") return devicesCount;
    if (id === "contacts") return contactsCount;
    return 0;
  }
</script>

<!-- Integrated Liquid Glass Sidebar -->
<aside
  aria-label="Primary Navigation"
  class="liquid-sidebar hidden md:flex flex-col justify-between w-16 lg:w-56 border-r border-white/[0.1] bg-white/[0.03] backdrop-blur-2xl py-3 px-2 lg:px-3 z-20 shrink-0 select-none"
>
  <!-- Top Brand Subtitle (Desktop lg+) -->
  <div class="hidden lg:block px-2.5 pb-3 mb-2 border-b border-white/[0.08]">
    <div class="text-sm font-bold text-white tracking-tight">Raydrop</div>
    <div class="text-[11px] text-slate-400">Your P2P Mesh. Reimagined.</div>
  </div>

  <!-- Navigation List -->
  <div class="flex-1 overflow-y-auto overflow-x-hidden space-y-0.5 pr-0.5">
    {#each RAIL_ITEMS as item}
      {@const isDisabled = item.id === "remote" && !$appSettings.discoverable}
      {@const isActive = $activeMainTab === item.id}
      {@const badgeCount = getBadgeCount(
        item.id,
        $activeTransfers.length,
        $totalUnreadCount,
        $lanContacts.length,
        $cloudMyDevices.length,
        $cloudContacts.length,
      )}

      <button
        type="button"
        disabled={isDisabled}
        on:click={() => {
          if (!isDisabled) activeMainTab.set(item.id);
        }}
        title={isDisabled
          ? "Remote Desktop disabled while Hidden (Offline)"
          : item.label}
        class="group relative w-full flex items-center justify-center lg:justify-between gap-2.5 px-2.5 lg:px-3 py-2 rounded-xl text-[13px] font-medium transition-all duration-150 {isDisabled
          ? 'opacity-35 cursor-not-allowed text-slate-600'
          : isActive
            ? 'liquid-nav-active bg-[#007AFF] text-white shadow-sm cursor-pointer font-semibold'
            : 'text-slate-300 hover:text-white hover:bg-white/[0.08] cursor-pointer'}"
      >
        <div class="flex items-center gap-2.5 min-w-0">
          <svelte:component
            this={item.icon}
            class="w-4 h-4 shrink-0 {isActive ? 'text-white' : 'text-slate-400 group-hover:text-white'}"
          />
          <span class="hidden lg:inline truncate">{item.label}</span>
        </div>

        {#if badgeCount > 0}
          <span
            class="hidden lg:inline-flex items-center justify-center min-w-[20px] h-5 px-1.5 rounded-full text-[10px] font-bold font-mono {isActive
              ? 'bg-white/25 text-white'
              : 'bg-white/10 text-slate-200'}"
          >
            {badgeCount}
          </span>
          <span
            class="lg:hidden absolute -top-0.5 -right-0.5 min-w-[15px] h-[15px] px-1 rounded-full bg-[#007AFF] text-white text-[9px] font-bold font-mono flex items-center justify-center"
          >
            {badgeCount}
          </span>
        {/if}
      </button>
    {/each}
  </div>

  <!-- Bottom Utility Actions (Matches Lychee OS Reference) -->
  <div class="pt-2.5 mt-2 border-t border-white/[0.08] space-y-1">
    <button
      type="button"
      on:click={() => settingsModalOpen.set(true)}
      class="w-full flex items-center justify-center lg:justify-start gap-2.5 px-2.5 lg:px-3 py-1.5 rounded-xl text-xs font-medium text-slate-300 hover:text-white hover:bg-white/[0.08] transition cursor-pointer"
      title="Settings"
    >
      <Settings class="w-4 h-4 text-slate-400 shrink-0" />
      <span class="hidden lg:inline">Settings</span>
    </button>

    <button
      type="button"
      on:click={() => authModalOpen.set(true)}
      class="w-full flex items-center justify-center lg:justify-start gap-2.5 px-2.5 lg:px-3 py-1.5 rounded-xl text-xs font-medium text-slate-300 hover:text-white hover:bg-white/[0.08] transition cursor-pointer"
      title={$appSettings.user_email ? $appSettings.user_email : "Sign In"}
    >
      {#if $appSettings.auth_token}
        <User class="w-4 h-4 text-slate-400 shrink-0" />
        <span class="hidden lg:inline truncate">{$appSettings.alias_name || "Account"}</span>
      {:else}
        <LogIn class="w-4 h-4 text-slate-400 shrink-0" />
        <span class="hidden lg:inline">Sign In</span>
      {/if}
    </button>
  </div>
</aside>
