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
    tag = clean_args[0] if clean_args else "v1.2.102"
    ver = tag.lstrip("v")
    title = f"Raydrop {tag}: RayBot Stdin Fix, DB Isolation & Cron Presets, Device Versions & MCP Fix"
    
    body = f"""<p align="center">
  <img src="https://raw.githubusercontent.com/ShadowOrgs/raydrop/main/assets/logo.png" alt="Raydrop Logo" width="220" />
</p>

<h2 align="center">Raydrop {tag}: RayBot Stdin Fix, DB Isolation & Cron Presets, Device Versions & MCP Fix</h2>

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

#### 🤖 RayBot & MCP Windows Fixes
- **Long-Prompt `stdin` Piping (Fixes `os error 206`):** Prompts > 4,000 chars for `agy`, `claude`, `codex`, `gemini`, and custom CLIs are now piped via `stdin` instead of CLI arguments, eliminating Windows command-line length errors in RayBot Chat UI.
- **MCP Library `npx` / `uvx` Windows Fix:** Automatic `.exe`/`.cmd`/`.bat` resolution and augmented `PATH` discovery across Node.js, npm, Volta, pnpm, Bun, `uv`/`uvx`, Python `Scripts`, WinGet, Scoop, and Chocolatey.

#### 🛠️ DB Admin Isolation, Cronjob Presets & Device Versions
- **Isolated Multi-DB Admin & Readiness Probe:** phpMyAdmin and Adminer now use per-process env credentials (`RAYDROP_DB_*`) and unique PHP `session.name` per connection (preventing cross-port DB/cookie collisions) and wait for HTTP readiness before auto-opening the browser (no more 404).
- **Cronjob Backup Presets & Strict Safe Restore:** Added standard Cronjob presets (`Every minute`, `Every 15 minutes`, `Every hour`, `Every day at midnight`, `Every Sunday`, `Every month on 1st`, `Every weekday`, `Custom`) with local-time matching, and strictly aborted Safe Restore whenever tables exist.
- **Device Version Badges & Full-Close Self-Update:** LAN & Cloud devices now display their Raydrop version (`vX.Y.Z`), and in-app MSI upgrades terminate child DB/SSH processes and fully exit Raydrop before installing.

#### 🔧 Remote SSH, Uptime, Game Mode & Copy History
- **Remote SSH & Uptime Upgrades:** Added SSH Test Connection, loaders/toasts, `Ctrl+Shift+C`/`V`, persistent terminal tabs (no disappearing console on active tab click), 24h per-check Uptime bars, and Raydrop Server public group status URL (`/status/<group_id>`).
- **Smooth Game Mode & Copy History Fix:** Game Mode uses the smooth Desktop-style cursor (no WebView2 pointer-lock freeze), and Copy History `Save & Copy` preserves the original image without creating duplicates.
"""
    update_release(tag=tag, title=title, body=body, wait_for_assets=wait_flag)
