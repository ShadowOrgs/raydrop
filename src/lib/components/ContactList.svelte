<script lang="ts">
  import { onMount } from "svelte";
  import { openWithLastDir } from "../utils/filePicker";
  import {
    appSettings,
    cloudMyDevices,
    cloudContacts,
    authModalOpen,
    activeMainTab,
    activeChatPeerId,
  } from "../stores/state";
  import { contacts, lanContacts, lanStatusMap, refreshLanStatuses } from "../stores/contacts";
  import LanInfoModal from "./LanInfoModal.svelte";
  import type { LanStatusInfo } from "../utils/tauri-ipc";
  import { peerAvatars, peerAvatarHashes, myAvatar, loadPeerAvatar } from "../stores/avatars";
  import { peerActivities, notifyToast } from "../stores/presence";
  import { Share2, Music } from "lucide-svelte";
  import {
    raydropApi,
    cloudApi,
    getApiBaseUrl,
    type Contact,
    type CloudDeviceNode,
    type CloudContactGroup,
  } from "../utils/tauri-ipc";
  import {
    Wifi,
    UserPlus,
    Send,
    FolderUp,
    Laptop,
    Users,
    Pencil,
    Trash2,
    Check,
    X,
    Mail,
    LogIn,
    ShieldCheck,
    ArrowLeft,
    MessageSquare,
    Network,
    Copy,
    HardDrive,
    Video,
    Zap,
    Power,
    RotateCcw,
    Moon,
    Loader2,
  } from "lucide-svelte";
  import RemoteExplorerModal from "./RemoteExplorerModal.svelte";
  import { createMeetingRoom, inviteContactToMeeting } from "../stores/meeting";
  import { formatLastOnline } from "../utils/time";
  import { getRankInfo } from "../utils/rank";
  import { triggerWakeOnLan } from "../stores/wol";
  import { chatGroups, handleOutgoingChatMessage } from "../stores/chat";

  let remoteBrowserTarget: { deviceId: string; alias: string } | null = null;
  let powerTarget: { deviceId: string; alias: string } | null = null;
  let powerAction: "restart" | "sleep" | "shutdown" = "restart";
  let powerPin = "";
  let powerSending = false;
  let powerFeedback: { ok: boolean; text: string } | null = null;
  let myDirectAddr: { ip: string; port: number } | null = null;

  async function sendEmergencyPower() {
    if (!powerTarget || !powerPin.trim()) return;
    powerSending = true;
    powerFeedback = null;
    try {
      await raydropApi.sendMeetingSignal(
        powerTarget.deviceId,
        `remote:power_${Date.now()}`,
        {
          type: "remote_emergency_power",
          action: powerAction,
          pin: powerPin.trim(),
        },
      );
      const label =
        powerAction === "restart"
          ? "Restart"
          : powerAction === "sleep"
            ? "Sleep"
            : "Power Off";
      powerFeedback = {
        ok: true,
        text: `Perintah ${label} dikirim langsung ke Rust engine ${powerTarget.alias}. (Pastikan PIN benar)`,
      };
    } catch (err: any) {
      powerFeedback = {
        ok: false,
        text: `Gagal mengirim perintah: ${err?.message || err}`,
      };
    } finally {
      powerSending = false;
    }
  }

  async function startMeetingWith(target: string | string[], alias: string) {
    activeMainTab.set("meeting");
    await createMeetingRoom(`Meeting with ${alias}`);
    await inviteContactToMeeting(target);
  }
  let directAddrCopied = false;
  let showConnectIpModal = false;
  let directConnectIp = "";
  let directConnectPort = 44325;
  let isConnectingIp = false;
  let directConnectError = "";
  let directConnectSuccess = "";

  onMount(async () => {
    try {
      myDirectAddr = await raydropApi.getDirectListenAddress();
    } catch (_) {}
  });

  async function copyDirectAddr() {
    if (!myDirectAddr) return;
    const str = `${myDirectAddr.ip}:${myDirectAddr.port}`;
    await navigator.clipboard.writeText(str);
    directAddrCopied = true;
    setTimeout(() => (directAddrCopied = false), 2000);
  }

  async function handleConnectByIp() {
    directConnectError = "";
    directConnectSuccess = "";
    if (!directConnectIp.trim()) {
      directConnectError = "Please enter an IP address";
      return;
    }
    isConnectingIp = true;
    try {
      const peer = await raydropApi.connectPeerByIp(
        directConnectIp.trim(),
        directConnectPort || 44325,
      );
      directConnectSuccess = `Connected to ${peer.alias_name}!`;
      const updated = await raydropApi.getContacts();
      contacts.set(updated);
      setTimeout(() => {
        showConnectIpModal = false;
        directConnectIp = "";
        directConnectSuccess = "";
      }, 1500);
    } catch (err: any) {
      directConnectError = String(err);
    } finally {
      isConnectingIp = false;
    }
  }

  function openChatWith(deviceId: string) {
    activeChatPeerId.set(deviceId);
    activeMainTab.set("chat");
  }

  let shareContactModal: { name: string; email: string; deviceId?: string } | null = null;
  let shareChatSearch = "";
  let shareCopied = false;
  let shareSendingId: string | null = null;

  function handleShareContact(name: string, email: string, deviceId?: string) {
    shareContactModal = { name, email, deviceId };
    shareChatSearch = "";
    shareCopied = false;
    shareSendingId = null;
  }

  async function copySharedContact() {
    if (!shareContactModal) return;
    const { name, email, deviceId } = shareContactModal;
    const shareText = deviceId
      ? `Raydrop Contact\nName: ${name}\nEmail: ${email}\nDevice ID: ${deviceId}`
      : `Raydrop Contact\nName: ${name}\nEmail: ${email}`;
    try {
      await navigator.clipboard.writeText(shareText);
      shareCopied = true;
      notifyToast("Contact Copied", `Info kontak ${name} disalin ke clipboard`, "cyan");
      setTimeout(() => (shareCopied = false), 2000);
    } catch (_) {
      notifyToast("Share Contact", shareText, "cyan");
    }
  }

  async function sendContactToChat(targetId: string, targetLabel: string, isGroup = false) {
    if (!shareContactModal || shareSendingId) return;
    shareSendingId = targetId;
    try {
      const payload = JSON.stringify({
        name: shareContactModal.name,
        email: shareContactModal.email,
        device_id: shareContactModal.deviceId || null,
      });
      const sent = isGroup
        ? await raydropApi.sendGroupChatMessage(targetId, payload, "contact_card", null)
        : await raydropApi.sendChatMessage(targetId, payload, "contact_card", null, null);
      handleOutgoingChatMessage(sent);
      notifyToast("Contact Sent", `Kontak ${shareContactModal.name} dikirim ke ${targetLabel}`, "emerald");
      shareContactModal = null;
      activeChatPeerId.set(targetId);
      activeMainTab.set("chat");
    } catch (err: any) {
      notifyToast("Send Failed", err?.toString() || "Gagal mengirim kontak ke chat", "rose");
    } finally {
      shareSendingId = null;
    }
  }

  $: shareRecipients = (() => {
    const items: { id: string; label: string; sub: string; isGroup: boolean; isOnline: boolean }[] = [];
    const seen = new Set<string>();
    for (const g of $chatGroups) {
      if (!seen.has(g.id)) {
        seen.add(g.id);
        items.push({ id: g.id, label: g.name, sub: `Group • ${g.members.length} members`, isGroup: true, isOnline: true });
      }
    }
    for (const g of $cloudContacts) {
      for (const dev of g.devices) {
        if (!seen.has(dev.device_id)) {
          seen.add(dev.device_id);
          items.push({
            id: dev.device_id,
            label: dev.device_name || g.name || "Peer",
            sub: `${g.name || g.email} • ${dev.is_online ? "Online" : "Offline"}`,
            isGroup: false,
            isOnline: dev.is_online,
          });
        }
      }
    }
    for (const dev of $cloudMyDevices) {
      if (dev.device_id === $appSettings.device_id) continue;
      if (!seen.has(dev.device_id)) {
        seen.add(dev.device_id);
        items.push({
          id: dev.device_id,
          label: dev.device_name || "My Device",
          sub: `My Device • ${dev.is_online ? "Online" : "Offline"}`,
          isGroup: false,
          isOnline: dev.is_online,
        });
      }
    }
    for (const c of $contacts) {
      if (!seen.has(c.device_id)) {
        seen.add(c.device_id);
        items.push({
          id: c.device_id,
          label: c.custom_name || c.alias_name || c.user_name || "Peer",
          sub: `${c.user_email || c.device_id.slice(0, 12)} • ${c.is_online ? "Online" : "Offline"}`,
          isGroup: false,
          isOnline: c.is_online,
        });
      }
    }
    const q = shareChatSearch.trim().toLowerCase();
    if (!q) return items;
    return items.filter((it) => it.label.toLowerCase().includes(q) || it.sub.toLowerCase().includes(q));
  })();

  let activeTab: "devices" | "contacts" | "lan" = "devices";
  let selectedLanBadge: { deviceId: string; deviceName: string; info: LanStatusInfo } | null = null;

  function openLanBadgeModal(deviceId: string, deviceName: string) {
    const info: LanStatusInfo = $lanStatusMap[deviceId] || {
      active: false,
      kind: "none",
      label: "WAN",
      detail: "Tidak ada jalur LAN aktif (menggunakan WAN / Relay)",
      ip: null,
      local_active: false,
      tailscale_active: false,
      mesh_active: false,
    };
    selectedLanBadge = { deviceId, deviceName, info };
    refreshLanStatuses();
  }

  $: if (
    $activeMainTab === "lan" ||
    $activeMainTab === "devices" ||
    $activeMainTab === "contacts"
  ) {
    activeTab = $activeMainTab;
  }

  function selectTab(tab: "devices" | "contacts" | "lan") {
    activeTab = tab;
    activeMainTab.set(tab);
  }
  let showAddContactModal = false;
  let newContactEmail = "";
  let errorMsg = "";

  let editingDeviceId: string | null = null;
  let editingDeviceName = "";

  let editingCustomNameDeviceId: string | null = null;
  let editingCustomNameValue = "";

  async function handleSaveContactCustomName(deviceId: string) {
    try {
      await raydropApi.setContactCustomName(
        deviceId,
        editingCustomNameValue.trim(),
      );
      const updated = await raydropApi.getContacts();
      contacts.set(updated);
    } catch (err) {
      console.warn("Failed to update contact custom name:", err);
    } finally {
      editingCustomNameDeviceId = null;
    }
  }

  $: localOnlyContacts = $contacts.filter((c) => {
    if (c.is_own_device) return false;
    if (!$cloudContacts || $cloudContacts.length === 0) return true;
    return (
      !c.user_email ||
      !$cloudContacts.some(
        (cg) => cg.email.toLowerCase() === (c.user_email || "").toLowerCase(),
      )
    );
  });

  $: for (const c of $contacts) {
    if (c.avatar_hash && (!$peerAvatars[c.device_id] || $peerAvatarHashes[c.device_id] !== c.avatar_hash)) {
      loadPeerAvatar(c.device_id, c.avatar_hash);
    }
  }

  async function syncWithCloud() {
    if (!$appSettings.auth_token) return;
    try {
      const baseUrl = getApiBaseUrl($appSettings.signaling_url);
      const state = await cloudApi.getState(baseUrl, $appSettings.auth_token);
      cloudMyDevices.set(state.my_devices);
      cloudContacts.set(state.contacts);
      const localList = await raydropApi.syncCloudDataToLocal(
        state.my_devices,
        state.contacts,
      );
      contacts.set(localList);
    } catch (e) {
      console.warn("Cloud sync warning:", e);
    }
  }

  async function handleAddContactByEmail() {
    errorMsg = "";
    if (!newContactEmail.trim() || !newContactEmail.includes("@")) {
      errorMsg = "Please enter a valid registered email address.";
      return;
    }
    if (!$appSettings.auth_token) {
      authModalOpen.set(true);
      return;
    }
    try {
      const baseUrl = getApiBaseUrl($appSettings.signaling_url);
      const res = await cloudApi.addContactByEmail(
        baseUrl,
        $appSettings.auth_token,
        newContactEmail.trim(),
      );
      cloudContacts.set(res.contacts);
      const localList = await raydropApi.syncCloudDataToLocal(
        $cloudMyDevices,
        res.contacts,
      );
      contacts.set(localList);
      newContactEmail = "";
      showAddContactModal = false;
    } catch (e: any) {
      errorMsg = e?.message || String(e);
    }
  }

  async function handleRenameDevice(deviceId: string) {
    if (!$appSettings.auth_token || !editingDeviceName.trim()) return;
    try {
      const baseUrl = getApiBaseUrl($appSettings.signaling_url);
      const res = await cloudApi.renameDevice(
        baseUrl,
        $appSettings.auth_token,
        deviceId,
        editingDeviceName.trim(),
      );
      cloudMyDevices.set(res.my_devices);
      if (deviceId === $appSettings.device_id) {
        appSettings.update((s) => ({
          ...s,
          alias_name: editingDeviceName.trim(),
        }));
      }
      const localList = await raydropApi.syncCloudDataToLocal(
        res.my_devices,
        $cloudContacts,
      );
      contacts.set(localList);
      editingDeviceId = null;
    } catch (e) {
      console.error(e);
    }
  }

  async function handleRemoveDevice(deviceId: string) {
    if (!$appSettings.auth_token) return;
    try {
      const baseUrl = getApiBaseUrl($appSettings.signaling_url);
      const res = await cloudApi.deleteDevice(
        baseUrl,
        $appSettings.auth_token,
        deviceId,
      );
      cloudMyDevices.set(res.my_devices);
      await raydropApi.deleteLocalContact({ deviceId });
      contacts.set(await raydropApi.getContacts());
    } catch (e) {
      console.error(e);
    }
  }

  async function handleContactTrustChange(email: string, nextTrust: string) {
    if (!$appSettings.auth_token) return;
    try {
      const baseUrl = getApiBaseUrl($appSettings.signaling_url);
      const res = await cloudApi.updateContactTrust(
        baseUrl,
        $appSettings.auth_token,
        email,
        nextTrust,
      );
      cloudContacts.set(res.contacts);
      await raydropApi.updateContactTrust(
        "",
        nextTrust as Contact["trust_level"],
        email,
      );
      contacts.set(await raydropApi.getContacts());
    } catch (e) {
      console.error(e);
    }
  }

  async function handleRemoveContact(email: string) {
    if (!$appSettings.auth_token) return;
    try {
      const baseUrl = getApiBaseUrl($appSettings.signaling_url);
      const res = await cloudApi.deleteContactByEmail(
        baseUrl,
        $appSettings.auth_token,
        email,
      );
      cloudContacts.set(res.contacts);
      await raydropApi.deleteLocalContact({ email });
      contacts.set(await raydropApi.getContacts());
    } catch (e) {
      console.error(e);
    }
  }

  async function handleLanTrustChange(peer: Contact, nextTrust: string) {
    await raydropApi.updateContactTrust(
      peer.device_id,
      nextTrust as Contact["trust_level"],
      peer.user_email,
    );
    contacts.set(await raydropApi.getContacts());
  }

  async function sendToDeviceId(
    deviceId: string,
    label: string,
    directory = false,
  ) {
    try {
      const isMobile = /Android|iPhone|iPad/i.test(navigator.userAgent);
      const shouldPickDir = directory && !isMobile;
      const selected = await openWithLastDir({
        multiple: true,
        directory: shouldPickDir,
        title: shouldPickDir
          ? `Send Folder to ${label}`
          : `Send Files to ${label}`,
      });
      if (!selected) return;
      const paths = Array.isArray(selected) ? selected : [selected];
      if (paths.length > 0) {
        await raydropApi.initiateTransfer(deviceId, paths);
        activeMainTab.set("transfers");
      }
    } catch (err: any) {
      console.error("Failed to send files:", err);
      const msg = err?.toString() || "";
      if (msg.includes("FolderPickerNotImplemented")) {
        alert(
          "Direct folder selection is not supported on Android. Please use Send Files.",
        );
      } else {
        alert("Failed to send files: " + (msg || "Unknown error"));
      }
    }
  }

  function pickPrimaryDevice(group: CloudContactGroup): CloudDeviceNode | null {
    return group.devices.find((d) => d.is_online) || group.devices[0] || null;
  }
</script>

<div
  class="flex flex-col h-full bg-slate-900/40 border border-slate-800/80 rounded-2xl overflow-hidden"
>
  <!-- Navigation Tabs -->
  <div
    class="p-3 sm:p-4 border-b border-slate-800/80 flex flex-wrap items-center justify-between gap-2 sm:gap-3 bg-slate-900/60 backdrop-blur-xl"
  >
    <div class="flex items-center gap-1.5 sm:gap-2 flex-wrap">
      <button
        type="button"
        on:click={() => activeMainTab.set("transfers")}
        class="hidden sm:flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-slate-800/80 hover:bg-slate-700 text-slate-300 hover:text-white text-xs font-semibold border border-slate-700 transition-colors"
        title="Return to Transfers & Streams"
      >
        <ArrowLeft class="w-3.5 h-3.5 text-cyan-400" />
        <span>Transfers</span>
      </button>

      <div
        class="flex items-center gap-1 bg-slate-950/70 p-1 rounded-xl border border-slate-800 overflow-x-auto max-w-full"
      >
        <button
          on:click={() => selectTab("devices")}
          class="flex items-center gap-1.5 px-2.5 sm:px-3 py-1.5 rounded-lg text-xs font-semibold transition-all shrink-0 {activeTab ===
          'devices'
            ? 'bg-cyan-500/20 text-cyan-300 border border-cyan-500/30'
            : 'text-slate-400 hover:text-slate-200'}"
        >
          <Laptop class="w-3.5 h-3.5" />
          <span>My Devices ({$cloudMyDevices.length})</span>
        </button>

        <button
          on:click={() => selectTab("contacts")}
          class="flex items-center gap-1.5 px-2.5 sm:px-3 py-1.5 rounded-lg text-xs font-semibold transition-all shrink-0 {activeTab ===
          'contacts'
            ? 'bg-cyan-500/20 text-cyan-300 border border-cyan-500/30'
            : 'text-slate-400 hover:text-slate-200'}"
        >
          <Users class="w-3.5 h-3.5" />
          <span>Contacts ({$cloudContacts.length})</span>
        </button>

        <button
          on:click={() => selectTab("lan")}
          class="flex items-center gap-1.5 px-2.5 sm:px-3 py-1.5 rounded-lg text-xs font-semibold transition-all shrink-0 {activeTab ===
          'lan'
            ? 'bg-cyan-500/20 text-cyan-300 border border-cyan-500/30'
            : 'text-slate-400 hover:text-slate-200'}"
        >
          <Wifi class="w-3.5 h-3.5" />
          <span>LAN Radar ({$lanContacts.length})</span>
        </button>
      </div>
    </div>

    {#if activeTab === "lan"}
      <button
        on:click={() => {
          directConnectError = "";
          directConnectSuccess = "";
          showConnectIpModal = true;
        }}
        class="flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-cyan-500 hover:bg-cyan-400 text-slate-950 font-bold text-xs transition-colors shadow-sm shadow-cyan-500/20 shrink-0 cursor-pointer"
      >
        <Network class="w-3.5 h-3.5" />
        <span class="hidden sm:inline">Connect by IP</span>
        <span class="sm:hidden">IP Connect</span>
      </button>
    {:else if $appSettings.auth_token}
      <button
        on:click={() => {
          errorMsg = "";
          showAddContactModal = true;
        }}
        class="flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-cyan-500 hover:bg-cyan-400 text-slate-950 font-bold text-xs transition-colors shadow-sm shadow-cyan-500/20 shrink-0 cursor-pointer"
      >
        <UserPlus class="w-3.5 h-3.5" />
        <span class="hidden sm:inline">Add by Email</span>
        <span class="sm:hidden">Add</span>
      </button>
    {/if}
  </div>

  <!-- Tab Contents -->
  <div class="flex-1 overflow-y-auto p-4 space-y-2.5">
    {#if activeTab === "devices"}
      {#if !$appSettings.auth_token}
        <div
          class="h-60 flex flex-col items-center justify-center text-center px-6"
        >
          <div
            class="w-12 h-12 rounded-2xl bg-cyan-500/10 border border-cyan-500/30 flex items-center justify-center mb-3 text-cyan-400"
          >
            <Laptop class="w-6 h-6" />
          </div>
          <p class="text-sm font-bold text-white">
            Sign in to manage your devices like Tailscale
          </p>
          <p class="text-xs text-slate-400 mt-1 max-w-sm">
            Link all your PCs and laptops under one email address for
            zero-prompt auto-accepted P2P transfers and persistent contacts.
          </p>
          <button
            on:click={() => authModalOpen.set(true)}
            class="mt-4 flex items-center gap-2 px-4 py-2 rounded-xl bg-cyan-500 hover:bg-cyan-400 text-slate-950 font-bold text-xs shadow-lg shadow-cyan-500/20"
          >
            <LogIn class="w-4 h-4" />
            <span>Sign In / Register Email</span>
          </button>
        </div>
      {:else}
        {#each $cloudMyDevices as dev (dev.device_id)}
          {@const isThisDevice = dev.device_id === $appSettings.device_id}
          <div
            class="p-3.5 rounded-xl bg-slate-900/90 border {isThisDevice
              ? 'border-cyan-500/40'
              : 'border-slate-800'} flex flex-col sm:flex-row sm:items-center justify-between gap-3"
          >
            <div class="flex items-center gap-3 min-w-0">
              <div
                class="relative w-10 h-10 rounded-xl bg-slate-800 border border-slate-700 flex items-center justify-center shrink-0"
              >
                {#if isThisDevice && $myAvatar}
                  <img
                    src={$myAvatar}
                    alt=""
                    class="w-full h-full object-cover rounded-xl"
                  />
                {:else if $peerAvatars[dev.device_id]}
                  <img
                    src={$peerAvatars[dev.device_id]}
                    alt=""
                    class="w-full h-full object-cover rounded-xl"
                  />
                {:else}
                  <Laptop class="w-5 h-5 text-cyan-400" />
                {/if}
                <span
                  class="absolute -bottom-0.5 -right-0.5 w-3 h-3 rounded-full ring-2 ring-slate-900 z-10 {dev.is_online ||
                  isThisDevice
                    ? 'bg-emerald-400'
                    : 'bg-slate-500'}"
                ></span>
              </div>
              <div class="min-w-0">
                {#if editingDeviceId === dev.device_id}
                  <div class="flex items-center gap-1.5">
                    <input
                      type="text"
                      bind:value={editingDeviceName}
                      class="px-2 py-0.5 rounded bg-slate-950 border border-cyan-500 text-xs text-white focus:outline-none"
                    />
                    <button
                      on:click={() => handleRenameDevice(dev.device_id)}
                      class="p-1 text-emerald-400 hover:bg-slate-800 rounded"
                    >
                      <Check class="w-3.5 h-3.5" />
                    </button>
                    <button
                      on:click={() => (editingDeviceId = null)}
                      class="p-1 text-slate-400 hover:bg-slate-800 rounded"
                    >
                      <X class="w-3.5 h-3.5" />
                    </button>
                  </div>
                {:else}
                  <div class="flex items-center gap-2 flex-wrap">
                    <p class="text-sm font-semibold text-slate-100 truncate">
                      {dev.device_name}
                    </p>
                    {#if isThisDevice}
                      <span
                        class="text-[10px] font-bold px-2 py-0.5 rounded-full bg-cyan-500/15 text-cyan-300 border border-cyan-500/30"
                      >
                        This Device
                      </span>
                    {:else}
                      <span
                        class="text-[10px] font-medium px-1.5 py-0.5 rounded bg-emerald-500/10 text-emerald-300 border border-emerald-500/20 flex items-center gap-1"
                      >
                        <ShieldCheck class="w-3 h-3" /> Auto-Accept
                      </span>
                    {/if}
                    <span
                      class="text-[10px] uppercase font-mono px-1.5 py-0.5 rounded bg-slate-800 text-slate-400 border border-slate-700"
                    >
                      {dev.os_type}
                    </span>
                    {#if dev.app_version}
                      <span
                        class="text-[10px] font-mono px-1.5 py-0.5 rounded bg-cyan-500/10 text-cyan-300 border border-cyan-500/25"
                        title="Raydrop Version"
                      >
                        v{dev.app_version}
                      </span>
                    {/if}
                    {#if !isThisDevice && $lanStatusMap[dev.device_id]?.active}
                      {@const lanInfo = $lanStatusMap[dev.device_id]}
                      <button
                        type="button"
                        on:click|stopPropagation={() => openLanBadgeModal(dev.device_id, dev.device_name)}
                        class="text-[10px] font-semibold px-2 py-0.5 rounded-full border flex items-center gap-1 cursor-pointer transition {lanInfo.kind === 'tailscale'
                          ? 'bg-indigo-500/15 hover:bg-indigo-500/25 text-indigo-300 border-indigo-500/30'
                          : lanInfo.kind === 'raydrop_mesh'
                            ? 'bg-sky-500/15 hover:bg-sky-500/25 text-sky-300 border-sky-500/30'
                            : 'bg-emerald-500/15 hover:bg-emerald-500/25 text-emerald-300 border-emerald-500/30'}"
                        title="Klik untuk melihat detail koneksi LAN"
                      >
                        <Wifi class="w-3 h-3" />
                        <span>LAN • {lanInfo.kind === 'tailscale' ? 'Tailscale' : lanInfo.kind === 'raydrop_mesh' ? 'Mesh' : 'Local'}</span>
                      </button>
                    {/if}
                  </div>
                {/if}
                <div class="flex items-center gap-1.5 text-xs font-mono text-slate-400 truncate mt-0.5 flex-wrap">
                  <span class="truncate">{dev.device_id}</span>
                  <span class="text-slate-600">•</span>
                  <span class="{dev.is_online || isThisDevice ? 'text-emerald-400 font-sans font-medium' : 'text-slate-400 font-sans'}">
                    {isThisDevice ? 'Online (This Device)' : formatLastOnline(dev.last_seen_at, dev.is_online)}
                  </span>
                  {#if dev.last_ip}
                    <span class="text-slate-600">•</span>
                    <span class="text-slate-500">{dev.last_ip}</span>
                  {/if}
                </div>
              </div>
            </div>

            <div
              class="flex items-center gap-1.5 flex-wrap w-full sm:w-auto justify-end pt-2 sm:pt-0 border-t sm:border-t-0 border-slate-800/60"
            >
              <button
                on:click={() => {
                  editingDeviceId = dev.device_id;
                  editingDeviceName = dev.device_name;
                }}
                class="p-1.5 rounded-lg bg-slate-800/80 hover:bg-slate-700 text-slate-300 border border-slate-700"
                title="Rename Device"
              >
                <Pencil class="w-3.5 h-3.5" />
              </button>

              {#if !isThisDevice}
                {#if !dev.is_online}
                  <button
                    on:click={() => triggerWakeOnLan(dev.device_id, dev.device_name)}
                    class="flex items-center gap-1 px-2.5 py-1.5 rounded-lg bg-amber-500/15 hover:bg-amber-500 text-amber-300 hover:text-slate-950 border border-amber-500/30 text-xs font-semibold transition-all"
                    title="Wake up device via Wake-on-LAN"
                  >
                    <Zap class="w-3.5 h-3.5" />
                    <span>Wake</span>
                  </button>
                {/if}
                <button
                  on:click={() => openChatWith(dev.device_id)}
                  class="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-indigo-500/15 hover:bg-indigo-500 text-indigo-300 hover:text-slate-950 border border-indigo-500/30 text-xs font-semibold transition-all"
                  title="P2P Chat"
                >
                  <MessageSquare class="w-3.5 h-3.5" />
                  <span>Chat</span>
                </button>
                <button
                  on:click={() =>
                    sendToDeviceId(dev.device_id, dev.device_name, false)}
                  class="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-cyan-500/15 hover:bg-cyan-500 text-cyan-300 hover:text-slate-950 border border-cyan-500/30 text-xs font-semibold transition-all"
                >
                  <Send class="w-3.5 h-3.5" />
                  <span>Files</span>
                </button>
                <button
                  on:click={() =>
                    sendToDeviceId(dev.device_id, dev.device_name, true)}
                  class="p-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-300 border border-slate-700"
                  title="Send Folder"
                >
                  <FolderUp class="w-4 h-4" />
                </button>
                <button
                  on:click={() =>
                    (remoteBrowserTarget = {
                      deviceId: dev.device_id,
                      alias: dev.device_name,
                    })}
                  class="p-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-indigo-300 hover:text-indigo-200 border border-indigo-500/30"
                  title="Browse Remote Files"
                >
                  <HardDrive class="w-4 h-4" />
                </button>
                <button
                  on:click={() => {
                    powerTarget = { deviceId: dev.device_id, alias: dev.device_name };
                    powerAction = "restart";
                    powerFeedback = null;
                  }}
                  class="flex items-center gap-1 px-2.5 py-1.5 rounded-lg bg-rose-500/15 hover:bg-rose-500 text-rose-300 hover:text-white border border-rose-500/30 text-xs font-semibold transition-all"
                  title="Remote Power (Restart, Sleep, Power Off)"
                >
                  <Power class="w-3.5 h-3.5" />
                  <span>Power</span>
                </button>
                <button
                  on:click={() => handleRemoveDevice(dev.device_id)}
                  class="p-1.5 rounded-lg bg-rose-500/10 hover:bg-rose-500/20 text-rose-400 border border-rose-500/20"
                  title="Remove Device from Account"
                >
                  <Trash2 class="w-3.5 h-3.5" />
                </button>
              {/if}
            </div>
          </div>
        {/each}
      {/if}
    {:else if activeTab === "contacts"}
      {#if !$appSettings.auth_token && localOnlyContacts.length === 0}
        <div
          class="h-60 flex flex-col items-center justify-center text-center px-6"
        >
          <div
            class="w-12 h-12 rounded-2xl bg-cyan-500/10 border border-cyan-500/30 flex items-center justify-center mb-3 text-cyan-400"
          >
            <Users class="w-6 h-6" />
          </div>
          <p class="text-sm font-semibold text-slate-200">No contacts yet</p>
          <p class="text-xs text-slate-400 mt-1 max-w-sm">
            Contacts are automatically added when you chat and reply to peers,
            or you can sign in to sync contacts across all your devices.
          </p>
          <button
            on:click={() => authModalOpen.set(true)}
            class="mt-4 px-4 py-2 rounded-xl bg-cyan-500 hover:bg-cyan-400 text-slate-950 font-bold text-xs shadow-lg shadow-cyan-500/20"
          >
            Sign In with Email
          </button>
        </div>
      {:else}
        <!-- Cloud Account Contacts -->
        {#each $cloudContacts as group (group.email)}
          {@const primaryDev = pickPrimaryDevice(group)}
          {@const primaryAvatar = primaryDev
            ? $peerAvatars[primaryDev.device_id]
            : null}
          <div
            class="p-3.5 rounded-xl bg-slate-900/90 border border-slate-800 space-y-3"
          >
            <div
              class="flex flex-col sm:flex-row sm:items-center justify-between gap-3"
            >
              <div class="flex items-center gap-3 min-w-0">
                <div
                  class="relative w-10 h-10 rounded-xl bg-slate-800 border border-slate-700 flex items-center justify-center shrink-0"
                >
                  {#if primaryAvatar}
                    <img
                      src={primaryAvatar}
                      alt={group.name}
                      class="w-full h-full object-cover rounded-xl"
                    />
                  {:else}
                    <div class="font-bold text-xs text-cyan-300">
                      {group.name.slice(0, 2).toUpperCase()}
                    </div>
                  {/if}
                  <span
                    class="absolute -bottom-0.5 -right-0.5 w-3 h-3 rounded-full ring-2 ring-slate-900 z-10 {group.is_online
                      ? 'bg-emerald-400'
                      : 'bg-slate-500'}"
                  ></span>
                </div>
                <div class="min-w-0">
                  <div class="flex items-center gap-2 flex-wrap">
                    <p class="text-sm font-bold text-white truncate">
                      {group.name}
                    </p>
                    <span
                      class="text-[10px] font-mono px-2 py-0.5 rounded-full bg-slate-800 text-cyan-300 border border-slate-700"
                    >
                      {group.devices.length} device(s)
                    </span>
                  </div>
                  <p class="text-xs font-mono text-slate-400 truncate">
                    {group.email}
                  </p>
                  {#each group.devices.filter((d) => $peerActivities[d.device_id]?.is_playing).slice(0, 1) as actDev}
                    <div class="mt-1 inline-flex items-center gap-1.5 px-2 py-0.5 rounded-full bg-amber-500/15 border border-amber-500/30 text-[10px] font-medium text-amber-300 max-w-full">
                      <Music class="w-3 h-3 shrink-0 animate-pulse" />
                      <span class="truncate">Listening to {$peerActivities[actDev.device_id].title}</span>
                    </div>
                  {/each}
                </div>
              </div>

              <div
                class="flex items-center gap-1.5 flex-wrap w-full sm:w-auto justify-between sm:justify-end pt-2 sm:pt-0 border-t sm:border-t-0 border-slate-800/60"
              >
                <select
                  value={group.trust_level}
                  on:change={(e) =>
                    handleContactTrustChange(
                      group.email,
                      e.currentTarget.value,
                    )}
                  class="flex-1 sm:flex-initial bg-slate-950 border border-slate-700/80 rounded-lg px-2 py-1.5 text-[11px] text-slate-300 focus:outline-none focus:border-cyan-500"
                >
                  <option value="ask">Ask</option>
                  <option value="trusted_auto_accept">Auto-Accept</option>
                  <option value="blocked">Blocked</option>
                </select>

                {#if primaryDev}
                  <div class="flex items-center gap-1.5 shrink-0">
                    <button
                      on:click={() => openChatWith(primaryDev.device_id)}
                      class="flex items-center gap-1.5 px-2.5 sm:px-3 py-1.5 rounded-lg bg-indigo-500/15 hover:bg-indigo-500 text-indigo-300 hover:text-slate-950 border border-indigo-500/30 text-xs font-semibold transition-all"
                      title="P2P Chat"
                    >
                      <MessageSquare class="w-3.5 h-3.5" />
                      <span>Chat</span>
                    </button>
                    <button
                      on:click={() =>
                        sendToDeviceId(
                          primaryDev.device_id,
                          `${group.name} (${primaryDev.device_name})`,
                          false,
                        )}
                      class="flex items-center gap-1.5 px-2.5 sm:px-3 py-1.5 rounded-lg bg-cyan-500/15 hover:bg-cyan-500 text-cyan-300 hover:text-slate-950 border border-cyan-500/30 text-xs font-semibold transition-all"
                    >
                      <Send class="w-3.5 h-3.5" />
                      <span>Send</span>
                    </button>
                    <button
                      on:click={() =>
                        startMeetingWith(
                          group.devices.map((d) => d.device_id),
                          group.name,
                        )}
                      class="flex items-center gap-1.5 px-2.5 sm:px-3 py-1.5 rounded-lg bg-emerald-500/15 hover:bg-emerald-500 text-emerald-300 hover:text-slate-950 border border-emerald-500/30 text-xs font-semibold transition-all"
                      title="Invite all user devices to Online Meeting"
                    >
                      <Video class="w-3.5 h-3.5" />
                      <span>Meet</span>
                    </button>
                  </div>
                {/if}

                <button
                  on:click={() =>
                    handleShareContact(
                      group.name,
                      group.email,
                      primaryDev?.device_id,
                    )}
                  class="p-1.5 rounded-lg bg-cyan-500/10 hover:bg-cyan-500/20 text-cyan-300 border border-cyan-500/25 shrink-0 cursor-pointer"
                  title="Share Contact"
                >
                  <Share2 class="w-3.5 h-3.5" />
                </button>
                <button
                  on:click={() => handleRemoveContact(group.email)}
                  class="p-1.5 rounded-lg bg-rose-500/10 hover:bg-rose-500/20 text-rose-400 border border-rose-500/20 shrink-0"
                  title="Remove Contact"
                >
                  <Trash2 class="w-3.5 h-3.5" />
                </button>
              </div>
            </div>

            <!-- List of Contact's Devices -->
            {#if group.devices.length > 0}
              <div class="pt-2.5 border-t border-slate-800/80">
                <div
                  class="text-[11px] font-semibold text-slate-400 mb-2 flex items-center justify-between"
                >
                  <span>Linked Devices ({group.devices.length}):</span>
                  <span class="text-[10px] text-slate-500 font-mono"
                    >Set initials or send files directly</span
                  >
                </div>
                <div class="grid grid-cols-1 sm:grid-cols-2 gap-2">
                  {#each group.devices as cdev (cdev.device_id)}
                    {@const devLocalContact = $contacts.find(
                      (c) => c.device_id === cdev.device_id,
                    )}
                    {@const customNick = devLocalContact?.custom_name}
                    {@const devAvatar = $peerAvatars[cdev.device_id]}
                    <div
                      class="p-2.5 rounded-xl bg-slate-950/70 border border-slate-800/90 flex flex-col justify-between gap-2"
                    >
                      <div
                        class="flex items-center justify-between gap-2 min-w-0"
                      >
                        <div class="flex items-center gap-2 min-w-0">
                          <div
                            class="relative w-7 h-7 rounded-lg bg-slate-800 flex items-center justify-center shrink-0"
                          >
                            {#if devAvatar}
                              <img
                                src={devAvatar}
                                alt=""
                                class="w-full h-full object-cover rounded-lg"
                              />
                            {:else}
                              <Laptop class="w-3.5 h-3.5 text-cyan-400" />
                            {/if}
                            <span
                              class="absolute -bottom-0.5 -right-0.5 w-2.5 h-2.5 rounded-full ring-2 ring-slate-950 z-10 {cdev.is_online
                                ? 'bg-emerald-400'
                                : 'bg-slate-500'}"
                            ></span>
                          </div>
                          <div class="min-w-0">
                            {#if editingCustomNameDeviceId === cdev.device_id}
                              <form
                                class="flex items-center gap-1"
                                on:submit|preventDefault={() =>
                                  handleSaveContactCustomName(cdev.device_id)}
                              >
                                <input
                                  type="text"
                                  bind:value={editingCustomNameValue}
                                  placeholder="Initial / nickname..."
                                  class="bg-slate-900 border border-cyan-500/50 rounded px-1.5 py-0.5 text-xs text-white focus:outline-none"
                                  autofocus
                                />
                                <button
                                  type="submit"
                                  class="p-0.5 text-emerald-400 hover:bg-slate-800 rounded"
                                >
                                  <Check class="w-3 h-3" />
                                </button>
                                <button
                                  type="button"
                                  on:click={() =>
                                    (editingCustomNameDeviceId = null)}
                                  class="p-0.5 text-slate-400 hover:bg-slate-800 rounded"
                                >
                                  <X class="w-3 h-3" />
                                </button>
                              </form>
                            {:else}
                              <div class="flex items-center gap-1.5">
                                <span
                                  class="text-xs font-semibold text-white truncate"
                                >
                                  {customNick
                                    ? `${customNick} (${cdev.device_name})`
                                    : cdev.device_name}
                                </span>
                                <button
                                  type="button"
                                  on:click={() => {
                                    editingCustomNameDeviceId = cdev.device_id;
                                    editingCustomNameValue = customNick || "";
                                  }}
                                  class="p-0.5 text-slate-500 hover:text-cyan-400 rounded"
                                  title="Set initial / nickname"
                                >
                                  <Pencil class="w-2.5 h-2.5" />
                                </button>
                                {#if $lanStatusMap[cdev.device_id]?.active}
                                  {@const lanInfo = $lanStatusMap[cdev.device_id]}
                                  <button
                                    type="button"
                                    on:click|stopPropagation={() => openLanBadgeModal(cdev.device_id, cdev.device_name)}
                                    class="text-[9px] font-semibold px-1.5 py-0.5 rounded-full border flex items-center gap-1 cursor-pointer shrink-0 transition {lanInfo.kind === 'tailscale'
                                      ? 'bg-indigo-500/15 hover:bg-indigo-500/25 text-indigo-300 border-indigo-500/30'
                                      : lanInfo.kind === 'raydrop_mesh'
                                        ? 'bg-sky-500/15 hover:bg-sky-500/25 text-sky-300 border-sky-500/30'
                                        : 'bg-emerald-500/15 hover:bg-emerald-500/25 text-emerald-300 border-emerald-500/30'}"
                                    title="Klik untuk melihat detail koneksi LAN"
                                  >
                                    <Wifi class="w-2.5 h-2.5" />
                                    <span>LAN</span>
                                  </button>
                                {/if}
                              </div>
                            {/if}
                            <p
                              class="text-[10px] font-mono text-slate-400 truncate"
                            >
                              <span class="uppercase text-slate-500"
                                >{cdev.os_type}</span
                              >
                              {#if cdev.app_version}
                                <span class="text-cyan-400 font-semibold"> • v{cdev.app_version}</span>
                              {/if}
                              {#if cdev.last_ip}
                                <span> • {cdev.last_ip}</span>
                              {/if}
                              <span
                                class={cdev.is_online
                                  ? "text-emerald-400 font-sans font-medium"
                                  : "text-slate-400 font-sans"}
                              >
                                • {formatLastOnline(cdev.last_seen_at, cdev.is_online)}</span
                              >
                            </p>
                          </div>
                        </div>
                      </div>

                      <div
                        class="flex items-center gap-1.5 pt-1.5 border-t border-slate-800/60 justify-end"
                      >
                        <button
                          on:click={() => openChatWith(cdev.device_id)}
                          class="px-2 py-1 rounded-lg bg-indigo-500/10 hover:bg-indigo-500/20 text-indigo-300 text-[11px] font-medium transition flex items-center gap-1"
                          title="Chat with {cdev.device_name}"
                        >
                          <MessageSquare class="w-3 h-3" />
                          <span>Chat</span>
                        </button>
                        <button
                          on:click={() =>
                            sendToDeviceId(
                              cdev.device_id,
                              `${group.name} - ${customNick || cdev.device_name}`,
                              false,
                            )}
                          class="px-2 py-1 rounded-lg bg-cyan-500/10 hover:bg-cyan-500/20 text-cyan-300 text-[11px] font-medium transition flex items-center gap-1"
                          title="Send Files to {cdev.device_name}"
                        >
                          <Send class="w-3 h-3" />
                          <span>Files</span>
                        </button>
                        <button
                          on:click={() =>
                            sendToDeviceId(
                              cdev.device_id,
                              `${group.name} - ${customNick || cdev.device_name}`,
                              true,
                            )}
                          class="p-1 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-300 transition"
                          title="Send Folder to {cdev.device_name}"
                        >
                          <FolderUp class="w-3.5 h-3.5" />
                        </button>
                        {#if true}
                        {@const localRec = $contacts.find((x) => x.device_id === cdev.device_id)}
                        {@const meshStatus = localRec?.mesh_status || "none"}
                        {#if meshStatus === "approved"}
                          <button
                            on:click={() => raydropApi.revokeDirectMesh(cdev.device_id)}
                            class="px-2 py-1 rounded-lg bg-emerald-500/15 hover:bg-rose-500/20 text-emerald-300 hover:text-rose-300 border border-emerald-500/30 hover:border-rose-500/30 text-[11px] font-semibold transition flex items-center gap-1 cursor-pointer"
                            title="Direct Mesh Virtual LAN Active (Click to disconnect)"
                          >
                            <Wifi class="w-3 h-3" />
                            <span>Mesh LAN</span>
                          </button>
                        {:else if meshStatus === "pending_in"}
                          <button
                            on:click={() => raydropApi.respondDirectMesh(cdev.device_id, true)}
                            class="px-2 py-1 rounded-lg bg-emerald-500 hover:bg-emerald-400 text-slate-950 text-[11px] font-bold transition cursor-pointer"
                            title="Approve Direct Mesh Virtual LAN connection"
                          >
                            Approve Mesh
                          </button>
                          <button
                            on:click={() => raydropApi.respondDirectMesh(cdev.device_id, false)}
                            class="px-2 py-1 rounded-lg bg-slate-800 hover:bg-rose-500/20 text-slate-300 hover:text-rose-300 text-[11px] font-medium transition cursor-pointer"
                            title="Decline Direct Mesh request"
                          >
                            Decline
                          </button>
                        {:else if meshStatus === "pending_out"}
                          <span
                            class="px-2 py-1 rounded-lg bg-amber-500/10 text-amber-300 border border-amber-500/25 text-[11px] font-medium"
                            title="Waiting for peer approval"
                          >
                            Mesh Pending...
                          </span>
                        {:else}
                          <button
                            on:click={() => raydropApi.requestDirectMesh(cdev.device_id)}
                            class="px-2 py-1 rounded-lg bg-slate-800 hover:bg-sky-500/20 text-slate-300 hover:text-sky-300 border border-slate-700 hover:border-sky-500/40 text-[11px] font-medium transition flex items-center gap-1 cursor-pointer"
                            title="Connect as Virtual LAN peer via Raydrop Direct Mesh"
                          >
                            <Wifi class="w-3 h-3" />
                            <span>+ Mesh LAN</span>
                          </button>
                        {/if}
                        {/if}
                        <button
                          on:click={() =>
                            (remoteBrowserTarget = {
                              deviceId: cdev.device_id,
                              alias: `${group.name} - ${customNick || cdev.device_name}`,
                            })}
                          class="p-1 rounded-lg bg-slate-800 hover:bg-slate-700 text-indigo-300 hover:text-indigo-200 border border-indigo-500/30"
                          title="Browse Remote Files"
                        >
                          <HardDrive class="w-3.5 h-3.5" />
                        </button>
                      </div>
                    </div>
                  {/each}
                </div>
              </div>
            {/if}
          </div>
        {/each}

        <!-- Direct / Replied Chat Contacts & Unlinked Peers -->
        {#if localOnlyContacts.length > 0}
          <div class="pt-2">
            <h4
              class="text-xs font-bold text-slate-400 uppercase tracking-wider mb-2"
            >
              Discovered & Chat Contacts ({localOnlyContacts.length})
            </h4>
            <div class="space-y-2.5">
              {#each localOnlyContacts as peer (peer.device_id)}
                {@const peerAvatar = $peerAvatars[peer.device_id]}
                <div
                  class="p-3 rounded-xl bg-slate-900/80 border border-slate-800 flex flex-col sm:flex-row sm:items-center justify-between gap-3"
                >
                  <div class="flex items-center gap-3 min-w-0">
                    <div
                      class="relative w-10 h-10 rounded-xl bg-slate-800 border border-slate-700 flex items-center justify-center shrink-0"
                    >
                      {#if peerAvatar}
                        <img
                          src={peerAvatar}
                          alt={peer.alias_name}
                          class="w-full h-full object-cover rounded-xl"
                        />
                      {:else}
                        <div class="font-bold text-xs text-cyan-300">
                          {(peer.custom_name || peer.alias_name)
                            .slice(0, 2)
                            .toUpperCase()}
                        </div>
                      {/if}
                      <span
                        class="absolute -bottom-0.5 -right-0.5 w-3 h-3 rounded-full ring-2 ring-slate-900 z-10 {peer.is_online
                          ? 'bg-emerald-400'
                          : 'bg-slate-500'}"
                      ></span>
                    </div>

                    <div class="min-w-0">
                      {#if editingCustomNameDeviceId === peer.device_id}
                        <form
                          class="flex items-center gap-1 mb-1"
                          on:submit|preventDefault={() =>
                            handleSaveContactCustomName(peer.device_id)}
                        >
                          <input
                            type="text"
                            bind:value={editingCustomNameValue}
                            placeholder="Initial / nickname..."
                            class="bg-slate-950 border border-cyan-500 rounded px-2 py-0.5 text-xs text-white focus:outline-none"
                            autofocus
                          />
                          <button
                            type="submit"
                            class="p-1 text-emerald-400 hover:bg-slate-800 rounded"
                          >
                            <Check class="w-3.5 h-3.5" />
                          </button>
                          <button
                            type="button"
                            on:click={() => (editingCustomNameDeviceId = null)}
                            class="p-1 text-slate-400 hover:bg-slate-800 rounded"
                          >
                            <X class="w-3.5 h-3.5" />
                          </button>
                        </form>
                      {:else}
                        <div class="flex items-center gap-1.5 flex-wrap">
                          <p class="text-sm font-bold text-white truncate">
                            {peer.custom_name
                              ? `${peer.custom_name} (${peer.alias_name})`
                              : peer.alias_name}
                          </p>
                          <button
                            type="button"
                            on:click={() => {
                              editingCustomNameDeviceId = peer.device_id;
                              editingCustomNameValue = peer.custom_name || "";
                            }}
                            class="p-1 text-slate-400 hover:text-cyan-400 rounded transition"
                            title="Set initial / nickname"
                          >
                            <Pencil class="w-3 h-3" />
                          </button>
                          <span
                            class="text-[9px] uppercase font-mono px-1.5 py-0.2 rounded bg-slate-800 text-slate-400 border border-slate-700"
                          >
                            {peer.os_type}
                          </span>
                          {#if peer.app_version}
                            <span
                              class="text-[9px] font-mono px-1.5 py-0.2 rounded bg-cyan-500/10 text-cyan-300 border border-cyan-500/25"
                              title="Raydrop Version"
                            >
                              v{peer.app_version}
                            </span>
                          {/if}
                          <span
                            class="text-[9px] uppercase font-mono px-1.5 py-0.2 rounded bg-slate-800 text-cyan-300 border border-slate-700"
                          >
                            {peer.network_type}
                          </span>
                          {#if true}
                            {@const pRank = getRankInfo(peer.rank_exp || 0)}
                            <span
                              class="text-[9px] font-semibold px-1.5 py-0.5 rounded-full"
                              style={pRank.badgeStyle}
                              title="{pRank.tierName} Level {pRank.level} ({pRank.exp.toLocaleString()} EXP)"
                            >
                              {pRank.icon} {pRank.tierName} Lv.{pRank.level}
                            </span>
                          {/if}
                        </div>
                      {/if}
                      <p class="text-xs font-mono text-slate-400 truncate">
                        {peer.user_email || peer.device_id}
                        <span
                          class={peer.is_online
                            ? "text-emerald-400 font-sans font-medium"
                            : "text-slate-400 font-sans"}
                        >
                          • {formatLastOnline(peer.last_seen_at, peer.is_online)}</span
                        >
                      </p>
                    </div>
                  </div>

                  <div
                    class="flex items-center gap-1.5 shrink-0 justify-end pt-2 sm:pt-0 border-t sm:border-t-0 border-slate-800/60"
                  >
                    <button
                      on:click={() => openChatWith(peer.device_id)}
                      class="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-indigo-500/15 hover:bg-indigo-500 text-indigo-300 hover:text-slate-950 border border-indigo-500/30 text-xs font-semibold transition-all"
                      title="P2P Chat"
                    >
                      <MessageSquare class="w-3.5 h-3.5" />
                      <span>Chat</span>
                    </button>
                    <button
                      on:click={() =>
                        sendToDeviceId(
                          peer.device_id,
                          peer.custom_name || peer.alias_name,
                          false,
                        )}
                      class="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-cyan-500/15 hover:bg-cyan-500 text-cyan-300 hover:text-slate-950 border border-cyan-500/30 text-xs font-semibold transition-all"
                    >
                      <Send class="w-3.5 h-3.5" />
                      <span>Files</span>
                    </button>
                    <button
                      on:click={() =>
                        sendToDeviceId(
                          peer.device_id,
                          peer.custom_name || peer.alias_name,
                          true,
                        )}
                      class="p-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-300 border border-slate-700"
                      title="Send Folder"
                    >
                      <FolderUp class="w-4 h-4" />
                    </button>
                    <button
                      on:click={() =>
                        (remoteBrowserTarget = {
                          deviceId: peer.device_id,
                          alias: peer.custom_name || peer.alias_name,
                        })}
                      class="p-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-indigo-300 hover:text-indigo-200 border border-indigo-500/30"
                      title="Browse Remote Files"
                    >
                      <HardDrive class="w-4 h-4" />
                    </button>
                    <button
                      type="button"
                      on:click={() =>
                        startMeetingWith(
                          peer.device_id,
                          peer.custom_name || peer.alias_name,
                        )}
                      class="p-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-emerald-300 hover:text-emerald-200 border border-emerald-500/30"
                      title="Start Voice / Video Meeting"
                    >
                      <Video class="w-4 h-4" />
                    </button>
                  </div>
                </div>
              {/each}
            </div>
          </div>
        {/if}
      {/if}
    {:else}
      <!-- LAN Radar Tab -->
      <!-- My Direct IP:Port Banner (AP Isolation Bypass) -->
      <div class="p-3.5 rounded-xl bg-slate-900/90 border border-slate-800 flex flex-col sm:flex-row sm:items-center justify-between gap-3">
        <div class="flex items-center gap-2.5 min-w-0">
          <div class="w-8 h-8 rounded-lg bg-cyan-500/15 border border-cyan-500/30 text-cyan-400 flex items-center justify-center shrink-0">
            <Network class="w-4 h-4" />
          </div>
          <div class="min-w-0">
            <div class="flex items-center gap-2 flex-wrap">
              <span class="text-xs font-semibold text-white">My Direct LAN Address:</span>
              <span class="text-xs font-mono font-bold text-cyan-300 bg-cyan-950/80 px-2 py-0.5 rounded border border-cyan-800/50">
                {myDirectAddr ? `${myDirectAddr.ip}:${myDirectAddr.port}` : 'Detecting local IP...'}
              </span>
              {#if myDirectAddr}
                <button
                  type="button"
                  on:click={copyDirectAddr}
                  class="flex items-center gap-1 text-[11px] text-slate-400 hover:text-cyan-300 font-mono transition cursor-pointer"
                  title="Copy Direct IP and Port"
                >
                  {#if directAddrCopied}
                    <Check class="w-3 h-3 text-emerald-400" />
                    <span class="text-emerald-400">Copied</span>
                  {:else}
                    <Copy class="w-3 h-3" />
                    <span>Copy</span>
                  {/if}
                </button>
              {/if}
            </div>
            <p class="text-[11px] text-slate-400 mt-0.5">
              Connect directly across isolated Wi-Fi or router AP-isolation without multicast mDNS.
            </p>
          </div>
        </div>
        <button
          type="button"
          on:click={() => {
            directConnectError = '';
            directConnectSuccess = '';
            showConnectIpModal = true;
          }}
          class="px-3 py-1.5 rounded-xl bg-slate-800 hover:bg-slate-700 text-xs font-semibold text-cyan-300 border border-slate-700 transition flex items-center gap-1.5 shrink-0 self-start sm:self-auto cursor-pointer"
        >
          <Network class="w-3.5 h-3.5 text-cyan-400" />
          <span>Connect by IP</span>
        </button>
      </div>

      {#each $lanContacts as peer (peer.device_id)}
        {@const localContact = $contacts.find(
          (c) => c.device_id === peer.device_id,
        )}
        {@const customNick = localContact?.custom_name}
        {@const lanAvatar = $peerAvatars[peer.device_id]}
        <div
          class="p-3.5 rounded-xl bg-slate-900/90 border border-slate-800 flex flex-col sm:flex-row sm:items-center justify-between gap-3"
        >
          <div class="flex items-center gap-3 min-w-0">
            <div
              class="relative w-10 h-10 rounded-xl bg-slate-800 border border-slate-700 flex items-center justify-center shrink-0"
            >
              {#if lanAvatar}
                <img
                  src={lanAvatar}
                  alt=""
                  class="w-full h-full object-cover rounded-xl"
                />
              {:else}
                <Laptop class="w-5 h-5 text-cyan-400" />
              {/if}
              <span
                class="absolute -bottom-0.5 -right-0.5 w-3 h-3 rounded-full ring-2 ring-slate-900 z-10 bg-emerald-400"
              ></span>
            </div>
            <div class="min-w-0">
              {#if editingCustomNameDeviceId === peer.device_id}
                <form
                  class="flex items-center gap-1 mb-1"
                  on:submit|preventDefault={() =>
                    handleSaveContactCustomName(peer.device_id)}
                >
                  <input
                    type="text"
                    bind:value={editingCustomNameValue}
                    placeholder="Initial / nickname..."
                    class="bg-slate-950 border border-cyan-500 rounded px-2 py-0.5 text-xs text-white focus:outline-none"
                    autofocus
                  />
                  <button
                    type="submit"
                    class="p-1 text-emerald-400 hover:bg-slate-800 rounded"
                  >
                    <Check class="w-3.5 h-3.5" />
                  </button>
                  <button
                    type="button"
                    on:click={() => (editingCustomNameDeviceId = null)}
                    class="p-1 text-slate-400 hover:bg-slate-800 rounded"
                  >
                    <X class="w-3.5 h-3.5" />
                  </button>
                </form>
              {:else}
                <div class="flex items-center gap-2 flex-wrap">
                  <p class="text-sm font-semibold text-slate-100 truncate">
                    {customNick
                      ? `${customNick} (${peer.alias_name})`
                      : peer.alias_name}
                  </p>
                  <button
                    type="button"
                    on:click={() => {
                      editingCustomNameDeviceId = peer.device_id;
                      editingCustomNameValue = customNick || "";
                    }}
                    class="p-0.5 text-slate-500 hover:text-cyan-400 rounded"
                    title="Set initial / nickname"
                  >
                    <Pencil class="w-2.5 h-2.5" />
                  </button>
                  {#if peer.user_email}
                    <span class="text-[11px] font-mono text-cyan-300 truncate"
                      >{peer.user_email}</span
                    >
                  {/if}
                  {#if true}
                    {@const pRank = getRankInfo(peer.rank_exp || 0)}
                    <span
                      class="text-[10px] font-semibold px-2 py-0.5 rounded-full"
                      style={pRank.badgeStyle}
                      title="{pRank.tierName} Level {pRank.level} ({pRank.exp.toLocaleString()} EXP)"
                    >
                      {pRank.icon} {pRank.tierName} Lv.{pRank.level}
                    </span>
                  {/if}
                </div>
              {/if}
              <p class="text-xs font-mono text-slate-400 truncate mt-0.5">
                {peer.device_id}
                <span class="text-emerald-400 font-sans font-medium">• {formatLastOnline(peer.last_seen_at, peer.is_online)}</span>
                {#if peer.last_known_ip}
                  <span class="text-slate-500">• {peer.last_known_ip}</span>
                {/if}
              </p>
            </div>
          </div>

          <div
            class="flex items-center gap-1.5 flex-wrap w-full sm:w-auto justify-between sm:justify-end pt-2 sm:pt-0 border-t sm:border-t-0 border-slate-800/60"
          >
            <select
              value={peer.trust_level}
              on:change={(e) =>
                handleLanTrustChange(peer, e.currentTarget.value)}
              class="flex-1 sm:flex-initial bg-slate-950 border border-slate-700/80 rounded-lg px-2 py-1.5 text-[11px] text-slate-300 focus:outline-none focus:border-cyan-500"
            >
              <option value="ask">Ask</option>
              <option value="trusted_auto_accept">Auto-Accept</option>
              <option value="blocked">Blocked</option>
            </select>

            <div class="flex items-center gap-1.5 shrink-0">
              <button
                on:click={() => openChatWith(peer.device_id)}
                class="flex items-center gap-1.5 px-2.5 sm:px-3 py-1.5 rounded-lg bg-indigo-500/15 hover:bg-indigo-500 text-indigo-300 hover:text-slate-950 border border-indigo-500/30 text-xs font-semibold transition-all"
                title="P2P Chat"
              >
                <MessageSquare class="w-3.5 h-3.5" />
                <span>Chat</span>
              </button>
              <button
                on:click={() =>
                  sendToDeviceId(peer.device_id, peer.alias_name, false)}
                class="flex items-center gap-1.5 px-2.5 sm:px-3 py-1.5 rounded-lg bg-cyan-500/15 hover:bg-cyan-500 text-cyan-300 hover:text-slate-950 border border-cyan-500/30 text-xs font-semibold transition-all"
              >
                <Send class="w-3.5 h-3.5" />
                <span>Files</span>
              </button>
              <button
                on:click={() =>
                  sendToDeviceId(peer.device_id, peer.alias_name, true)}
                class="p-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-300 border border-slate-700"
                title="Send Folder"
              >
                <FolderUp class="w-4 h-4" />
              </button>
              <button
                on:click={() =>
                  (remoteBrowserTarget = {
                    deviceId: peer.device_id,
                    alias: peer.alias_name,
                  })}
                class="p-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-indigo-300 hover:text-indigo-200 border border-indigo-500/30"
                title="Browse Remote Files"
              >
                <HardDrive class="w-4 h-4" />
              </button>
              <button
                type="button"
                on:click={() => startMeetingWith(peer.device_id, peer.alias_name)}
                class="p-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-emerald-300 hover:text-emerald-200 border border-emerald-500/30"
                title="Start Voice / Video Meeting"
              >
                <Video class="w-4 h-4" />
              </button>
            </div>
          </div>
        </div>
      {:else}
        <div
          class="h-56 flex flex-col items-center justify-center text-center px-6"
        >
          <Wifi class="w-8 h-8 text-cyan-400/70 animate-pulse mb-2" />
          <p class="text-sm font-medium text-slate-300">
            Scanning local Wi-Fi / LAN via mDNS...
          </p>
          <p class="text-xs text-slate-500 mt-1 max-w-xs">
            Any device running Raydrop on the same local network will appear
            here automatically.
          </p>
        </div>
      {/each}
    {/if}
  </div>
</div>

<!-- Add Contact by Email Modal -->
{#if showAddContactModal}
  <div
    class="fixed inset-0 z-50 bg-slate-950/80 backdrop-blur-sm flex items-center justify-center p-4"
  >
    <div
      class="w-full max-w-md max-h-[90vh] overflow-y-auto bg-slate-900 border border-slate-800 rounded-2xl p-6 shadow-2xl"
    >
      <h3 class="text-base font-bold text-white">Add Contact by Email</h3>
      <p class="text-xs text-slate-400 mt-1">
        Enter the email address of a registered Raydrop user. Their devices and
        online status will sync automatically and persist in your account.
      </p>

      <div class="mt-4">
        <label
          for="contact-email-input"
          class="block text-xs font-medium text-slate-300 mb-1"
        >
          Peer Email Address
        </label>
        <input
          id="contact-email-input"
          type="email"
          bind:value={newContactEmail}
          placeholder="friend@example.com"
          class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-800 text-sm text-white focus:outline-none focus:border-cyan-500"
        />
        {#if errorMsg}
          <p class="text-xs text-rose-400 mt-2">{errorMsg}</p>
        {/if}
      </div>

      <div class="flex items-center justify-end gap-2 mt-6">
        <button
          on:click={() => (showAddContactModal = false)}
          class="px-4 py-2 rounded-xl bg-slate-800 hover:bg-slate-700 text-xs font-semibold text-slate-300"
        >
          Cancel
        </button>
        <button
          on:click={handleAddContactByEmail}
          class="px-4 py-2 rounded-xl bg-cyan-500 hover:bg-cyan-400 text-xs font-bold text-slate-950"
        >
          Add Contact
        </button>
      </div>
    </div>
  </div>
{/if}

<!-- Direct IP Connect Modal -->
{#if showConnectIpModal}
  <div
    class="fixed inset-0 z-50 bg-slate-950/80 backdrop-blur-sm flex items-center justify-center p-4 select-none"
  >
    <div
      class="w-full max-w-md max-h-[90vh] overflow-y-auto bg-slate-900 border border-slate-800 rounded-2xl p-5 shadow-2xl flex flex-col gap-4 animate-in fade-in zoom-in-95 duration-150"
    >
      <div class="flex items-center justify-between pb-3 border-b border-slate-800">
        <div class="flex items-center gap-2">
          <Network class="w-4 h-4 text-cyan-400" />
          <h3 class="text-sm font-bold text-white">Direct LAN / IP Connection</h3>
        </div>
        <button
          type="button"
          on:click={() => (showConnectIpModal = false)}
          class="p-1 rounded-lg text-slate-400 hover:text-white hover:bg-slate-800 transition cursor-pointer"
        >
          <X class="w-4 h-4" />
        </button>
      </div>

      <p class="text-xs text-slate-300">
        Bypasses Wi-Fi Client Isolation, router firewalls, and subnets by probing the target device's direct Raydrop listen port.
      </p>

      <div class="space-y-3">
        <div>
          <label for="direct-ip-input" class="block text-xs font-medium text-slate-300 mb-1">
            Target IP Address
          </label>
          <input
            id="direct-ip-input"
            type="text"
            bind:value={directConnectIp}
            placeholder="e.g. 192.168.1.105"
            class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-800 text-xs font-mono text-white focus:outline-none focus:border-cyan-500"
          />
        </div>

        <div>
          <label for="direct-port-input" class="block text-xs font-medium text-slate-300 mb-1">
            Port (Default: 44325)
          </label>
          <input
            id="direct-port-input"
            type="number"
            bind:value={directConnectPort}
            placeholder="44325"
            class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-800 text-xs font-mono text-white focus:outline-none focus:border-cyan-500"
          />
        </div>

        {#if directConnectError}
          <div class="p-2.5 rounded-xl bg-rose-500/10 border border-rose-500/30 text-xs text-rose-300">
            {directConnectError}
          </div>
        {/if}

        {#if directConnectSuccess}
          <div class="p-2.5 rounded-xl bg-emerald-500/10 border border-emerald-500/30 text-xs text-emerald-300 flex items-center gap-2">
            <Check class="w-4 h-4" />
            <span>{directConnectSuccess}</span>
          </div>
        {/if}
      </div>

      <div class="flex items-center justify-end gap-2 pt-2 border-t border-slate-800">
        <button
          type="button"
          on:click={() => (showConnectIpModal = false)}
          class="px-4 py-2 rounded-xl bg-slate-800 hover:bg-slate-700 text-xs font-semibold text-slate-300 transition cursor-pointer"
        >
          Cancel
        </button>
        <button
          type="button"
          on:click={handleConnectByIp}
          disabled={isConnectingIp}
          class="px-4 py-2 rounded-xl bg-cyan-500 hover:bg-cyan-400 disabled:opacity-50 text-xs font-bold text-slate-950 shadow-md shadow-cyan-500/20 transition flex items-center gap-1.5 cursor-pointer"
        >
          {#if isConnectingIp}
            <span class="animate-spin text-xs">⏳</span>
            <span>Probing Peer...</span>
          {:else}
            <Network class="w-3.5 h-3.5" />
            <span>Connect Now</span>
          {/if}
        </button>
      </div>
    </div>
  </div>
{/if}

{#if remoteBrowserTarget}
  <RemoteExplorerModal
    peerDeviceId={remoteBrowserTarget.deviceId}
    peerAlias={remoteBrowserTarget.alias}
    onClose={() => (remoteBrowserTarget = null)}
  />
{/if}

{#if selectedLanBadge}
  <LanInfoModal
    deviceId={selectedLanBadge.deviceId}
    deviceName={selectedLanBadge.deviceName}
    info={$lanStatusMap[selectedLanBadge.deviceId] || selectedLanBadge.info}
    onClose={() => (selectedLanBadge = null)}
  />
{/if}

{#if powerTarget}
  <!-- svelte-ignore a11y-click-events-have-key-events -->
  <!-- svelte-ignore a11y-no-noninteractive-element-interactions -->
  <div
    class="fixed inset-0 z-50 bg-slate-950/80 backdrop-blur-sm flex items-center justify-center p-4"
    role="dialog"
    aria-modal="true"
    on:click={() => (powerTarget = null)}
  >
    <!-- svelte-ignore a11y-click-events-have-key-events -->
    <!-- svelte-ignore a11y-no-noninteractive-element-interactions -->
    <div
      class="w-full max-w-md bg-slate-900 border border-rose-500/30 rounded-2xl p-5 shadow-2xl space-y-4"
      role="document"
      on:click|stopPropagation
    >
      <div class="flex items-start justify-between">
        <div class="flex items-center gap-2.5">
          <div class="w-9 h-9 rounded-xl bg-rose-500/15 border border-rose-500/30 flex items-center justify-center text-rose-400">
            <Power class="w-4 h-4" />
          </div>
          <div>
            <h3 class="text-sm font-bold text-white">Remote Power Control</h3>
            <p class="text-[11px] text-slate-400 font-mono truncate max-w-[260px]">
              Target: {powerTarget.alias}
            </p>
          </div>
        </div>
        <button
          type="button"
          on:click={() => (powerTarget = null)}
          class="p-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-slate-400 hover:text-white cursor-pointer"
        >
          <X class="w-4 h-4" />
        </button>
      </div>

      <p class="text-[11px] text-slate-300 leading-relaxed bg-slate-950/70 border border-slate-800 rounded-xl p-2.5">
        Dikirim langsung ke <b>Rust engine</b> perangkat tujuan (tanpa WebRTC). Tetap bekerja meski UI/layar Remote Desktop sedang hang selama jaringan aktif.
      </p>

      <div class="grid grid-cols-3 gap-2">
        <button
          type="button"
          on:click={() => (powerAction = "restart")}
          class="p-2.5 rounded-xl border text-center flex flex-col items-center gap-1.5 cursor-pointer transition {powerAction === 'restart'
            ? 'bg-amber-500/20 border-amber-400 text-amber-200'
            : 'bg-slate-950 border-slate-800 text-slate-400 hover:text-white'}"
        >
          <RotateCcw class="w-4 h-4" />
          <span class="text-xs font-bold">Restart</span>
        </button>

        <button
          type="button"
          on:click={() => (powerAction = "sleep")}
          class="p-2.5 rounded-xl border text-center flex flex-col items-center gap-1.5 cursor-pointer transition {powerAction === 'sleep'
            ? 'bg-indigo-500/20 border-indigo-400 text-indigo-200'
            : 'bg-slate-950 border-slate-800 text-slate-400 hover:text-white'}"
        >
          <Moon class="w-4 h-4" />
          <span class="text-xs font-bold">Sleep</span>
        </button>

        <button
          type="button"
          on:click={() => (powerAction = "shutdown")}
          class="p-2.5 rounded-xl border text-center flex flex-col items-center gap-1.5 cursor-pointer transition {powerAction === 'shutdown'
            ? 'bg-rose-500/25 border-rose-400 text-rose-200'
            : 'bg-slate-950 border-slate-800 text-slate-400 hover:text-white'}"
        >
          <Power class="w-4 h-4" />
          <span class="text-xs font-bold">Power Off</span>
        </button>
      </div>

      <div>
        <label for="emergencyPowerPin" class="block text-[11px] font-semibold text-slate-300 mb-1">
          Remote Desktop PIN (Perangkat Tujuan)
        </label>
        <input
          id="emergencyPowerPin"
          type="password"
          bind:value={powerPin}
          placeholder="Masukkan 6-digit PIN Remote Desktop..."
          class="w-full px-3 py-2 rounded-xl bg-slate-950 border border-slate-700 text-xs text-white font-mono outline-none focus:border-rose-400"
        />
      </div>

      {#if powerFeedback}
        <div
          class="p-2.5 rounded-xl text-xs border {powerFeedback.ok
            ? 'bg-emerald-500/15 border-emerald-500/35 text-emerald-300'
            : 'bg-rose-500/15 border-rose-500/35 text-rose-300'}"
        >
          {powerFeedback.text}
        </div>
      {/if}

      <div class="flex items-center justify-end gap-2 pt-2 border-t border-slate-800">
        <button
          type="button"
          on:click={() => (powerTarget = null)}
          class="px-3.5 py-2 rounded-xl bg-slate-800 hover:bg-slate-700 text-xs font-semibold text-slate-300 cursor-pointer"
        >
          Close
        </button>
        <button
          type="button"
          disabled={powerSending || !powerPin.trim()}
          on:click={sendEmergencyPower}
          class="px-4 py-2 rounded-xl bg-rose-500 hover:bg-rose-400 text-white text-xs font-bold flex items-center gap-1.5 cursor-pointer"
        >
          {#if powerSending}
            <Loader2 class="w-3.5 h-3.5 animate-spin" />
            <span>Sending...</span>
          {:else}
            <Power class="w-3.5 h-3.5" />
            <span>
              {powerAction === "restart" ? "Restart Now" : powerAction === "sleep" ? "Sleep Now" : "Power Off Now"}
            </span>
          {/if}
        </button>
      </div>
    </div>
  </div>
{/if}

<!-- Share Contact Modal (Copy or Send Directly to Chat) -->
{#if shareContactModal}
  <!-- svelte-ignore a11y-click-events-have-key-events -->
  <!-- svelte-ignore a11y-no-static-element-interactions -->
  <div
    class="fixed inset-0 z-50 bg-black/75 backdrop-blur-sm flex items-center justify-center p-4"
    on:click|self={() => (shareContactModal = null)}
  >
    <div class="w-full max-w-md rounded-2xl bg-slate-900 border border-slate-800 p-5 shadow-2xl space-y-4">
      <div class="flex items-center justify-between pb-2 border-b border-slate-800">
        <div class="flex items-center gap-2">
          <Share2 class="w-4 h-4 text-cyan-400" />
          <h3 class="text-sm font-bold text-white">Share Contact</h3>
        </div>
        <button
          type="button"
          on:click={() => (shareContactModal = null)}
          class="p-1 rounded-lg text-slate-400 hover:text-white hover:bg-slate-800 cursor-pointer"
        >
          <X class="w-4 h-4" />
        </button>
      </div>

      <!-- Contact Preview & Copy Action -->
      <div class="p-3 rounded-xl bg-slate-950/75 border border-slate-800 flex items-center justify-between gap-3">
        <div class="min-w-0">
          <div class="text-xs font-bold text-white truncate">{shareContactModal.name}</div>
          {#if shareContactModal.email}
            <div class="text-[11px] text-slate-400 truncate">{shareContactModal.email}</div>
          {/if}
          {#if shareContactModal.deviceId}
            <div class="text-[10px] font-mono text-cyan-400/90 truncate mt-0.5">{shareContactModal.deviceId}</div>
          {/if}
        </div>
        <button
          type="button"
          on:click={copySharedContact}
          class="px-3 py-1.5 rounded-lg bg-slate-800 hover:bg-slate-700 text-xs font-semibold text-slate-200 border border-slate-700 flex items-center gap-1.5 shrink-0 cursor-pointer"
        >
          {#if shareCopied}
            <Check class="w-3.5 h-3.5 text-emerald-400" />
            <span>Copied</span>
          {:else}
            <Copy class="w-3.5 h-3.5 text-cyan-400" />
            <span>Copy</span>
          {/if}
        </button>
      </div>

      <!-- Send Directly to Chat -->
      <div class="space-y-2">
        <div class="text-[11px] font-semibold text-slate-300 uppercase tracking-wider">
          Or Send Directly to Chat
        </div>
        <input
          type="text"
          bind:value={shareChatSearch}
          placeholder="Search user, device, or group..."
          class="w-full px-3 py-1.5 rounded-xl bg-slate-950 border border-slate-800 text-xs text-white placeholder-slate-500 focus:outline-none focus:border-cyan-500/60"
        />
        <div class="max-h-56 overflow-y-auto space-y-1.5 pr-1">
          {#if shareRecipients.length === 0}
            <div class="text-center py-6 text-xs text-slate-500">
              No chat recipients found.
            </div>
          {:else}
            {#each shareRecipients as rec (rec.id)}
              <button
                type="button"
                disabled={shareSendingId !== null}
                on:click={() => sendContactToChat(rec.id, rec.label, rec.isGroup)}
                class="w-full p-2.5 rounded-xl bg-slate-950/60 hover:bg-slate-800/80 border border-slate-800/80 hover:border-cyan-500/40 flex items-center justify-between gap-2 text-left transition cursor-pointer disabled:opacity-50"
              >
                <div class="min-w-0 flex items-center gap-2.5">
                  <div class="w-8 h-8 rounded-full bg-cyan-500/15 border border-cyan-500/30 text-cyan-300 flex items-center justify-center text-xs font-bold shrink-0">
                    {#if rec.isGroup}
                      <Users class="w-3.5 h-3.5" />
                    {:else}
                      {rec.label.slice(0, 2).toUpperCase()}
                    {/if}
                  </div>
                  <div class="min-w-0">
                    <div class="text-xs font-semibold text-white truncate">{rec.label}</div>
                    <div class="text-[10px] text-slate-400 truncate">{rec.sub}</div>
                  </div>
                </div>
                <span class="px-2.5 py-1 rounded-lg bg-cyan-600/20 text-cyan-300 border border-cyan-500/30 text-[11px] font-semibold flex items-center gap-1 shrink-0">
                  {#if shareSendingId === rec.id}
                    <Loader2 class="w-3 h-3 animate-spin" />
                  {:else}
                    <Send class="w-3 h-3" />
                  {/if}
                  <span>Send</span>
                </span>
              </button>
            {/each}
          {/if}
        </div>
      </div>
    </div>
  </div>
{/if}
