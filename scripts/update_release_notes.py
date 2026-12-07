#!/usr/bin/env python3
import json
import subprocess
import urllib.request
import sys

def get_git_token():
    cred_proc = subprocess.Popen(
        ["git", "credential", "fill"],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    stdout, _ = cred_proc.communicate("protocol=https\nhost=github.com\n\n")
    for line in stdout.splitlines():
        if line.startswith("password="):
            return line[len("password="):].strip()
    return None

import time

def update_release(tag="v1.2.15", title=None, body=None, wait_for_assets=False):
    token = get_git_token()
    if not token:
        print("ERROR: GitHub token not found in git credentials.", file=sys.stderr)
        sys.exit(1)

    repo = "ShadowOrgs/raydrop"
    url = f"https://api.github.com/repos/{repo}/releases/tags/{tag}"
    headers = {
        "Authorization": f"Bearer {token}",
        "Accept": "application/vnd.github+json",
        "User-Agent": "Raydrop-Release-Updater",
    }

    max_attempts = 40 if wait_for_assets else 1
    for attempt in range(max_attempts):
        req = urllib.request.Request(url, headers=headers)
        try:
            with urllib.request.urlopen(req) as resp:
                release_data = json.loads(resp.read().decode("utf-8"))
            
            # If wait_for_assets is requested, check if binaries have arrived
            assets = release_data.get("assets", [])
            if wait_for_assets and len(assets) == 0 and attempt < max_attempts - 1:
                print(f"Release {tag} found, but assets are still compiling by GitHub Actions. Waiting 15s ({attempt+1}/{max_attempts})...")
                time.sleep(15)
                continue

            release_id = release_data["id"]
            patch_url = f"https://api.github.com/repos/{repo}/releases/{release_id}"

            payload = {}
            if title:
                payload["name"] = title
            if body:
                payload["body"] = body

            data = json.dumps(payload).encode("utf-8")
            patch_req = urllib.request.Request(patch_url, data=data, headers=headers, method="PATCH")
            patch_req.add_header("Content-Type", "application/json; charset=utf-8")

            with urllib.request.urlopen(patch_req) as patch_resp:
                result = json.loads(patch_resp.read().decode("utf-8"))
                print(f"Successfully updated release {tag} with {len(result.get('assets', []))} assets!")
                print(f"URL: {result.get('html_url')}")
            return
        except urllib.error.HTTPError as e:
            if e.code == 404:
                if wait_for_assets and attempt < max_attempts - 1:
                    print(f"Release {tag} not created yet (GitHub Action in progress). Waiting 15s ({attempt+1}/{max_attempts})...")
                    time.sleep(15)
                    continue
                # Fallback: create release
                create_url = f"https://api.github.com/repos/{repo}/releases"
                payload = {
                    "tag_name": tag,
                    "name": title or f"Raydrop {tag}",
                    "body": body or "",
                    "draft": False,
                    "prerelease": False,
                }
                data = json.dumps(payload).encode("utf-8")
                post_req = urllib.request.Request(create_url, data=data, headers=headers, method="POST")
                post_req.add_header("Content-Type", "application/json; charset=utf-8")
                with urllib.request.urlopen(post_req) as post_resp:
                    result = json.loads(post_resp.read().decode("utf-8"))
                    print(f"Successfully created release {tag}!")
                    print(f"URL: {result.get('html_url')}")
                return
            else:
                raise

if __name__ == "__main__":
    wait_flag = "--wait" in sys.argv
    clean_args = [a for a in sys.argv[1:] if not a.startswith("--")]
    tag = clean_args[0] if clean_args else "v1.2.116"
    ver = tag.lstrip("v")
    title = f"Raydrop {tag}: Remote Desktop PC-to-PC Fix, DB Cronjob Fix, LLM Bridge CLI Installer, RayBot Remote & Offline File Auto-Accept"
    
    body = f"""<p align="center">
  <img src="https://raw.githubusercontent.com/ShadowOrgs/raydrop/main/assets/logo.png" alt="Raydrop Logo" width="220" />
</p>

<h2 align="center">Raydrop {tag}: Remote Desktop PC-to-PC Fix, DB Cronjob Fix, LLM Bridge CLI Installer, RayBot Remote & Offline File Auto-Accept</h2>

<p align="center">
  <strong>Fast, Resumable, End-to-End Encrypted File Sharing Across Devices with Zero Server Storage, BitTorrent Swarm Engine & High-Speed Multi-Threaded Download Accelerator.</strong><br/>
  Available natively on <b>Windows</b>, <b>macOS</b>, <b>Linux</b>, and <b>Android</b>.
</p>

---

### 📦 Available Downloads

| Operating System | Package | Architecture | Download Link |
| :--- | :---: | :---: | :--- |
| **Windows** | `.msi` | x64 (64-bit) | [**Raydrop_{ver}_x64_en-US.msi**](https://github.com/ShadowOrgs/raydrop/releases/download/{tag}/Raydrop_{ver}_x64_en-US.msi) |
| **macOS** | `.dmg` | Universal (Apple Silicon & Intel) | [**Raydrop_{ver}_universal.dmg**](https://github.com/ShadowOrgs/raydrop/releases/download/{tag}/Raydrop_{ver}_universal.dmg) |
| **Linux (Debian / Ubuntu)** | `.deb` | x64 (amd64) | [**raydrop_{ver}_amd64.deb**](https://github.com/ShadowOrgs/raydrop/releases/download/{tag}/raydrop_{ver}_amd64.deb) |
| **Linux (Universal)** | `.AppImage` | x64 (amd64) | [**Raydrop_{ver}_amd64.AppImage**](https://github.com/ShadowOrgs/raydrop/releases/download/{tag}/Raydrop_{ver}_amd64.AppImage) |
| **Android** | `.apk` | ARM64 (`arm64-v8a`) | [**Raydrop-arm64-v8a.apk**](https://github.com/ShadowOrgs/raydrop/releases/download/{tag}/Raydrop-arm64-v8a.apk) |

---

### 🚀 What's New & Highlights in {tag}

#### 🖥️ Remote Desktop, DB Cronjob & Grouped Settings
- **Remote Desktop PC-to-PC Stability:** Fixed dual-path (WAN + LAN) out-of-order signaling race where `remote_auth_accepted` could revert `'connected'` back to `'connecting'`, added offer-wait watchdog, ICE candidate deduplication, RFC-compliant STUN server ordering, centered Disconnect button, and clean 1-line docked toolbar with auto-disconnect on quit.
- **Database Manager Daily Cronjob (`0 0 * * *`) & Backup Folders:** Fixed `cron_expr` SQLite migration order, upgraded the backup scheduler to 20s polling with 24h missed-run catch-up & 5/6-field cron support, and organized backups into `<download_dir>/db-backups/<db_name>/<YYYY-MM-DD>/`.
- **Categorized Settings Modal:** Split the configuration modal into 5 focused tabs (**General & UI**, **Downloads & IDM**, **Network & WoL**, **AI & RayBot**, and **Updates**).

#### 🤖 LLM Bridge & RayBot Upgrades
- **One-Click CLI Installer & Live PATH Refresh:** Added **Install CLI** buttons (`agy`, `claude`, `codex`, `gemini`, `opencode`) in LLM Bridge and dynamic OS Registry/shell `PATH` resolution so newly installed CLIs work in RayBot immediately without restarting Raydrop.
- **RayBot Provider/Model Picker & Auto-Fetch:** Select LLM providers and auto-fetched models directly in RayBot Chat UI and Settings; set `agy` default model to `gemini-4-hydrogen-medium`; auto-configured RayBot when enabling an LLM Bridge for the first time.
- **Remote RayBot Chat & Remote Project List:** Fixed missing `from_device_id` timeout in Remote RayBot relay and added remote PC project list & selection across Desktop and Mobile.

#### 💬 Offline Chat/Group File Auto-Accept & Queued Transfers
- **Offline Queuing & Auto-Resume:** Fixed the `transfer_history` SQL query for queued transfers, added a 15s `HELLO_ACK` relay timeout, enabled auto-accept for 1-on-1 & group chat file/image attachments, and ensured offline file transfers queue and resume automatically when the peer comes online.
"""
    update_release(tag=tag, title=title, body=body, wait_for_assets=wait_flag)
