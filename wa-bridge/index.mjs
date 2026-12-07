import makeWASocket, {
  DisconnectReason,
  useMultiFileAuthState,
  fetchLatestBaileysVersion,
  downloadMediaMessage,
  Browsers,
  proto,
} from "@whiskeysockets/baileys";
import pino from "pino";
import qrcode from "qrcode";
import fs from "fs";
import path from "path";
import readline from "readline";
import { extractDocumentText } from "./parse-doc.mjs";

const authDir = process.env.WA_AUTH_DIR || path.join(process.cwd(), "wa-session");
if (!fs.existsSync(authDir)) {
  fs.mkdirSync(authDir, { recursive: true });
}
const mediaDir = process.env.WA_MEDIA_DIR || path.join(authDir, "media");
if (!fs.existsSync(mediaDir)) {
  fs.mkdirSync(mediaDir, { recursive: true });
}

let sock = null;
let isConnected = false;
let latestQrDataUrl = null;
let reconnectTimer = null;
let manualDisconnect = false;

const sentMessageIds = new Set();
const sentMessageStore = new Map();
const lidToJidMap = new Map();
const jidToLidMap = new Map();

const msgRetryCounterCache = {
  store: new Map(),
  get(key) {
    return this.store.get(key);
  },
  set(key, value) {
    this.store.set(key, value);
  },
  del(key) {
    this.store.delete(key);
  },
  flushAll() {
    this.store.clear();
  },
};

function emit(type, payload = {}) {
  try {
    process.stdout.write(JSON.stringify({ type, ...payload }) + "\n");
  } catch (_) {}
}

function log(msg) {
  emit("log", { message: String(msg) });
}

function normalizeDigits(raw) {
  if (!raw) return "";
  let digits = String(raw).split("@")[0].split(":")[0].replace(/[^0-9]/g, "");
  if (!digits) return "";
  if (digits.startsWith("0")) {
    digits = "62" + digits.slice(1);
  }
  return digits;
}

function saveLidMapping(lid, jidOrPn) {
  if (!lid || !jidOrPn) return;
  const cleanLid = String(lid).split("@")[0]?.split(":")[0];
  const digits = normalizeDigits(jidOrPn);
  const cleanPnJid = digits ? `${digits}@s.whatsapp.net` : null;
  if (cleanLid && cleanPnJid) {
    const fullLid = `${cleanLid}@lid`;
    lidToJidMap.set(cleanLid, cleanPnJid);
    lidToJidMap.set(fullLid, cleanPnJid);
    jidToLidMap.set(cleanPnJid, fullLid);
    if (digits) jidToLidMap.set(digits, fullLid);
  }
}

function resolvePhoneFromJid(jid, senderPnHint = null) {
  if (!jid) return "";
  if (senderPnHint) {
    const d = normalizeDigits(senderPnHint);
    if (d) return d;
  }
  if (jid.endsWith("@s.whatsapp.net")) {
    return normalizeDigits(jid);
  }
  if (jid.endsWith("@lid")) {
    const raw = jid.split("@")[0].split(":")[0];
    const mapped = lidToJidMap.get(jid) || lidToJidMap.get(raw);
    if (mapped) return normalizeDigits(mapped);
  }
  return "";
}

function extractMessageText(msg) {
  const m = msg?.message;
  if (!m) return "";
  return (
    m.conversation ||
    m.extendedTextMessage?.text ||
    m.imageMessage?.caption ||
    m.videoMessage?.caption ||
    m.documentMessage?.caption ||
    m.buttonsResponseMessage?.selectedDisplayText ||
    m.listResponseMessage?.title ||
    m.templateButtonReplyMessage?.selectedDisplayText ||
    ""
  ).trim();
}

function cleanSocket() {
  if (reconnectTimer) {
    clearTimeout(reconnectTimer);
    reconnectTimer = null;
  }
  if (sock) {
    try {
      sock.ev.removeAllListeners("connection.update");
      sock.ev.removeAllListeners("messages.upsert");
      sock.ev.removeAllListeners("creds.update");
      sock.ev.removeAllListeners("chats.phoneNumberShare");
      sock.ev.removeAllListeners("contacts.upsert");
      sock.ev.removeAllListeners("contacts.update");
      sock.end(undefined);
    } catch (_) {}
    sock = null;
  }
}

async function connectWhatsApp() {
  manualDisconnect = false;
  cleanSocket();

  try {
    const { state, saveCreds } = await useMultiFileAuthState(authDir);
    let version;
    try {
      const latest = await fetchLatestBaileysVersion();
      version = latest.version;
    } catch (_) {
      version = undefined;
    }

    const logger = pino({ level: "silent" });
    const socket = makeWASocket({
      ...(version ? { version } : {}),
      auth: state,
      logger,
      printQRInTerminal: false,
      browser: Browsers.ubuntu("Chrome"),
      markOnlineOnConnect: true,
      msgRetryCounterCache,
      getMessage: async (key) => {
        if (key?.id && sentMessageStore.has(key.id)) {
          return sentMessageStore.get(key.id);
        }
        return proto.Message.fromObject({});
      },
    });

    sock = socket;
    emit("status", {
      connected: false,
      connecting: true,
      phone: null,
      name: null,
      qr_data_url: latestQrDataUrl,
    });

    socket.ev.on("creds.update", async () => {
      try {
        await saveCreds();
      } catch (e) {
        log(`creds save err: ${e?.message || e}`);
      }
    });

    socket.ev.on("connection.update", async (update) => {
      const { connection, lastDisconnect, qr } = update;

      if (qr) {
        try {
          latestQrDataUrl = await qrcode.toDataURL(qr, { width: 280, margin: 2 });
        } catch (_) {
          latestQrDataUrl = null;
        }
        isConnected = false;
        emit("qr", { qr_raw: qr, qr_data_url: latestQrDataUrl });
        emit("status", {
          connected: false,
          connecting: true,
          phone: null,
          name: null,
          qr_data_url: latestQrDataUrl,
        });
      }

      if (connection === "open") {
        isConnected = true;
        latestQrDataUrl = null;
        const myPhone = normalizeDigits(socket.user?.id || "");
        const myName = socket.user?.name || myPhone || "WhatsApp";
        log(`Connected as ${myName} (${myPhone})`);
        emit("status", {
          connected: true,
          connecting: false,
          phone: myPhone,
          name: myName,
          qr_data_url: null,
        });
      } else if (connection === "close") {
        isConnected = false;
        const statusCode = lastDisconnect?.error?.output?.statusCode;
        const loggedOut = statusCode === DisconnectReason.loggedOut;
        const reason = lastDisconnect?.error?.message || `status=${statusCode}`;
        log(`Disconnected (${reason}), loggedOut=${loggedOut}`);
        emit("status", {
          connected: false,
          connecting: !loggedOut && !manualDisconnect,
          phone: null,
          name: null,
          qr_data_url: null,
          last_error: loggedOut ? "Logged out from WhatsApp. Please scan QR again." : reason,
        });
        if (!loggedOut && !manualDisconnect) {
          reconnectTimer = setTimeout(() => connectWhatsApp(), 4000);
        }
      }
    });

    socket.ev.on("chats.phoneNumberShare", ({ lid, jid }) => {
      saveLidMapping(lid, jid);
    });

    socket.ev.on("contacts.upsert", (contacts) => {
      for (const c of contacts || []) {
        if (c.lid && (c.jid || c.id?.endsWith("@s.whatsapp.net"))) {
          saveLidMapping(c.lid, c.jid || c.id);
        }
      }
    });

    socket.ev.on("contacts.update", (updates) => {
      for (const c of updates || []) {
        if (c.lid && (c.jid || c.id?.endsWith("@s.whatsapp.net"))) {
          saveLidMapping(c.lid, c.jid || c.id);
        }
      }
    });

    socket.ev.on("messages.upsert", async ({ messages, type }) => {
      if (type !== "notify") return;
      for (const msg of messages || []) {
        if (!msg.message) continue;
        const msgId = msg.key?.id;
        if (msgId && sentMessageIds.has(msgId)) continue;

        const remoteJid = msg.key?.remoteJid;
        if (!remoteJid) continue;

        // Strictly drop status stories, broadcast lists, and newsletters/channels
        if (
          remoteJid === "status@broadcast" ||
          remoteJid.endsWith("@broadcast") ||
          remoteJid.endsWith("@newsletter")
        ) {
          continue;
        }

        const isGroup = remoteJid.endsWith("@g.us");
        const senderJid = isGroup ? msg.key?.participant || remoteJid : remoteJid;
        const senderPnHint = msg.key?.senderPn || msg.key?.participantPn || null;

        if (senderJid.endsWith("@lid") && senderPnHint) {
          saveLidMapping(senderJid, senderPnHint);
        }

        // Resolve real phone number (also attempt onWhatsApp lookup if still unknown LID)
        let senderPhone = resolvePhoneFromJid(senderJid, senderPnHint);
        if (!senderPhone && senderJid.endsWith("@lid")) {
          try {
            const rawLid = senderJid.split("@")[0].split(":")[0];
            const res = await socket.onWhatsApp(`${rawLid}@lid`);
            const found = res?.[0];
            if (found?.jid && found.jid.endsWith("@s.whatsapp.net")) {
              saveLidMapping(senderJid, found.jid);
              senderPhone = normalizeDigits(found.jid);
            }
          } catch (_) {}
        }

        const myPhone = normalizeDigits(socket.user?.id || "");
        const myLidRaw = (socket.user?.lid || "").split(":")[0].split("@")[0];
        const senderLidRaw = senderJid.endsWith("@lid") ? senderJid.split(":")[0].split("@")[0] : "";
        const isNoteToSelf = Boolean(
          msg.key?.fromMe &&
            !isGroup &&
            ((myPhone && senderPhone === myPhone) || (myLidRaw && senderLidRaw && myLidRaw === senderLidRaw))
        );
        if (msg.key?.fromMe && !isNoteToSelf) {
          continue;
        }

        const text = extractMessageText(msg);

        // Detect & download incoming Image / Voice Note / Document
        let mediaKind = null;
        let mediaPath = null;
        let mediaMime = null;
        let imageDataUrl = null;
        let fileName = null;
        let extractedText = null;

        const mObj = msg.message || {};
        const imgMsg = mObj.imageMessage;
        const audioMsg = mObj.audioMessage;
        const docMsg = mObj.documentMessage || mObj.documentWithCaptionMessage?.message?.documentMessage;

        if (imgMsg || audioMsg || docMsg) {
          try {
            const buf = await downloadMediaMessage(
              msg,
              "buffer",
              {},
              { logger, reuploadRequest: socket.updateMediaMessage }
            );
            if (buf && buf.length > 0) {
              if (imgMsg) {
                mediaKind = "image";
                mediaMime = imgMsg.mimetype || "image/jpeg";
                const ext = mediaMime.includes("png") ? "png" : mediaMime.includes("webp") ? "webp" : "jpg";
                mediaPath = path.join(mediaDir, `img_${Date.now()}_${msgId || "wa"}.${ext}`);
                fs.writeFileSync(mediaPath, buf);
                if (buf.length <= 8 * 1024 * 1024) {
                  imageDataUrl = `data:${mediaMime};base64,${buf.toString("base64")}`;
                }
              } else if (audioMsg) {
                mediaKind = "audio";
                mediaMime = audioMsg.mimetype || "audio/ogg";
                const ext = mediaMime.includes("mp4") || mediaMime.includes("m4a") ? "m4a" : mediaMime.includes("mpeg") ? "mp3" : "ogg";
                mediaPath = path.join(mediaDir, `voice_${Date.now()}_${msgId || "wa"}.${ext}`);
                fs.writeFileSync(mediaPath, buf);
              } else if (docMsg) {
                mediaKind = "document";
                mediaMime = docMsg.mimetype || "application/octet-stream";
                fileName = String(docMsg.fileName || `document_${Date.now()}`).replace(/[<>:"/\\|?*]/g, "_");
                mediaPath = path.join(mediaDir, `${Date.now()}_${fileName}`);
                fs.writeFileSync(mediaPath, buf);
                try {
                  const parsed = await extractDocumentText(mediaPath);
                  if (parsed && parsed.trim()) {
                    extractedText = parsed.trim().slice(0, 12000);
                  }
                } catch (_) {}
              }
            }
          } catch (mediaErr) {
            log(`Media download error: ${mediaErr?.message || mediaErr}`);
          }
        }

        if (!text && !mediaKind) continue;

        // Check if bot was @mentioned in a group
        const contextInfo =
          msg.message?.extendedTextMessage?.contextInfo ||
          msg.message?.imageMessage?.contextInfo ||
          msg.message?.videoMessage?.contextInfo ||
          null;
        const mentionedJids = contextInfo?.mentionedJid || [];
        const myRawId = (socket.user?.id || "").split(":")[0].split("@")[0];
        const myLid = (socket.user?.lid || "").split(":")[0].split("@")[0];
        const isMentioned = mentionedJids.some((mj) => {
          const clean = String(mj).split(":")[0].split("@")[0];
          return (myRawId && clean === myRawId) || (myLid && clean === myLid);
        });

        emit("incoming_message", {
          msg_id: msgId || "",
          chat_jid: remoteJid,
          sender_jid: senderJid,
          sender_phone: senderPhone,
          sender_name: msg.pushName || senderPhone || senderJid,
          is_group: isGroup,
          is_from_me: Boolean(msg.key?.fromMe),
          is_mentioned: isMentioned,
          text,
          media_kind: mediaKind,
          media_path: mediaPath,
          media_mime: mediaMime,
          image_data_url: imageDataUrl,
          file_name: fileName,
          extracted_text: extractedText,
          raw_key: msg.key,
          raw_message_stub: msg.message?.conversation
            ? { conversation: msg.message.conversation }
            : text
            ? { extendedTextMessage: { text } }
            : null,
        });
      }
    });
  } catch (err) {
    const errMsg = err?.message || String(err);
    log(`connectWhatsApp error: ${errMsg}`);
    emit("status", {
      connected: false,
      connecting: false,
      phone: null,
      name: null,
      qr_data_url: null,
      last_error: errMsg,
    });
  }
}

async function sendWhatsAppReply(cmd) {
  if (!sock || !isConnected) {
    emit("send_result", { req_id: cmd.req_id, ok: false, error: "WhatsApp not connected" });
    return;
  }

  let target = String(cmd.chat_jid || "").trim();
  if (!target) {
    emit("send_result", { req_id: cmd.req_id, ok: false, error: "Empty chat_jid" });
    return;
  }

  if (target.includes("@")) {
    const [userPart, domain] = target.split("@");
    target = `${userPart.split(":")[0]}@${domain}`;
  } else {
    target = `${normalizeDigits(target)}@s.whatsapp.net`;
  }

  // Alternate target fallback (LID <-> Phone JID) for strict WhatsApp MD routing
  let altTarget = null;
  if (target.endsWith("@lid")) {
    const mappedPn = lidToJidMap.get(target) || lidToJidMap.get(target.split("@")[0]);
    if (mappedPn && !mappedPn.endsWith("@lid")) {
      altTarget = `${mappedPn.split("@")[0].split(":")[0]}@s.whatsapp.net`;
    }
  } else if (target.endsWith("@s.whatsapp.net")) {
    const mappedLid = jidToLidMap.get(target) || jidToLidMap.get(target.split("@")[0]);
    if (mappedLid && mappedLid.endsWith("@lid")) {
      altTarget = `${mappedLid.split("@")[0].split(":")[0]}@lid`;
    }
  }

  let msgPayload = { text: String(cmd.text || "") };
  if (cmd.image_path && fs.existsSync(cmd.image_path)) {
    msgPayload = {
      image: fs.readFileSync(cmd.image_path),
      caption: String(cmd.text || ""),
    };
  }
  const sendOpts = {};
  if (cmd.quoted_key && cmd.quoted_message) {
    sendOpts.quoted = {
      key: { ...cmd.quoted_key, remoteJid: target },
      message: cmd.quoted_message,
    };
  }

  const sendWithTimeout = async (toJid, useQuoted = true) => {
    const opts = useQuoted ? sendOpts : {};
    let timer;
    const timeout = new Promise((_, reject) => {
      timer = setTimeout(() => reject(new Error(`Timeout 10s sending to ${toJid}`)), 10000);
    });
    try {
      const res = await Promise.race([sock.sendMessage(toJid, msgPayload, opts), timeout]);
      clearTimeout(timer);
      return res;
    } catch (e) {
      clearTimeout(timer);
      if (useQuoted && sendOpts.quoted) {
        return await sock.sendMessage(toJid, msgPayload, {});
      }
      throw e;
    }
  };

  try {
    const sent = await sendWithTimeout(target, true);
    if (sent?.key?.id) {
      sentMessageIds.add(sent.key.id);
      if (sentMessageIds.size > 1000) {
        const first = sentMessageIds.values().next().value;
        if (first) sentMessageIds.delete(first);
      }
      if (sent.message) {
        sentMessageStore.set(sent.key.id, sent.message);
        if (sentMessageStore.size > 500) {
          const oldest = sentMessageStore.keys().next().value;
          if (oldest) sentMessageStore.delete(oldest);
        }
      }
    }
    emit("send_result", { req_id: cmd.req_id, ok: true });
  } catch (err) {
    if (altTarget) {
      try {
        const fallbackSent = await sendWithTimeout(altTarget, true);
        if (fallbackSent?.key?.id) {
          sentMessageIds.add(fallbackSent.key.id);
          if (fallbackSent.message) sentMessageStore.set(fallbackSent.key.id, fallbackSent.message);
        }
        emit("send_result", { req_id: cmd.req_id, ok: true });
        return;
      } catch (err2) {
        emit("send_result", { req_id: cmd.req_id, ok: false, error: err2?.message || String(err2) });
        return;
      }
    }
    emit("send_result", { req_id: cmd.req_id, ok: false, error: err?.message || String(err) });
  }
}

const rl = readline.createInterface({ input: process.stdin, terminal: false });
rl.on("line", async (line) => {
  const trimmed = line.trim();
  if (!trimmed) return;
  let cmd;
  try {
    cmd = JSON.parse(trimmed);
  } catch (_) {
    return;
  }

  switch (cmd.action) {
    case "connect":
      await connectWhatsApp();
      break;
    case "disconnect":
      manualDisconnect = true;
      isConnected = false;
      latestQrDataUrl = null;
      cleanSocket();
      emit("status", { connected: false, connecting: false, phone: null, name: null, qr_data_url: null });
      break;
    case "logout":
      manualDisconnect = true;
      isConnected = false;
      latestQrDataUrl = null;
      try {
        await sock?.logout();
      } catch (_) {}
      cleanSocket();
      try {
        fs.rmSync(authDir, { recursive: true, force: true });
        fs.mkdirSync(authDir, { recursive: true });
      } catch (_) {}
      emit("status", { connected: false, connecting: false, phone: null, name: null, qr_data_url: null });
      break;
    case "send_typing":
      if (sock && isConnected && cmd.chat_jid) {
        try {
          await sock.sendPresenceUpdate("composing", cmd.chat_jid);
        } catch (_) {}
      }
      break;
    case "send_message":
      await sendWhatsAppReply(cmd);
      break;
    case "list_groups":
      if (!sock || !isConnected) {
        emit("groups_list", { req_id: cmd.req_id, groups: [], error: "Not connected" });
      } else {
        try {
          const all = await sock.groupFetchAllParticipating();
          const groups = Object.values(all || {}).map((g) => ({
            jid: g.id,
            subject: g.subject || g.id,
            size: Array.isArray(g.participants) ? g.participants.length : 0,
          }));
          groups.sort((a, b) => a.subject.localeCompare(b.subject));
          emit("groups_list", { req_id: cmd.req_id, groups });
        } catch (e) {
          emit("groups_list", { req_id: cmd.req_id, groups: [], error: e?.message || String(e) });
        }
      }
      break;
    case "sync_lids":
      if (sock && isConnected && Array.isArray(cmd.phones)) {
        for (const ph of cmd.phones) {
          const digits = normalizeDigits(ph);
          if (!digits) continue;
          try {
            const res = await sock.onWhatsApp(digits);
            for (const r of res || []) {
              if (r.lid) saveLidMapping(r.lid, `${digits}@s.whatsapp.net`);
            }
          } catch (_) {}
        }
      }
      break;
  }
});

emit("ready", {});
