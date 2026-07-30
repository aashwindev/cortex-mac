# Cortex for Mac

Local-first ambient capture agent for [Cortex](https://makecortex.com).

Captures screen and voice on your machine, queues events in local SQLite, and syncs them to your Cortex brain via `/api/capture/events`. Ambient evidence stays **agent-private** — it can inform answers with attribution but never merges into your owner profile.

## Requirements

- macOS
- Xcode Command Line Tools (`swiftc`, `codesign`)
- Rust (`cargo`)

## Install

```bash
git clone --depth 1 https://github.com/aashwindev/cortex-mac.git
./cortex-mac/install.sh
```

Then:

```bash
cortex login
cortex doctor
cortex install
```

`cortex login` pairs the agent with your Cortex API key from [Activate](https://makecortex.com/dashboard/activate).

## Source of truth

This repo is the public install mirror of `apps/cortex-mac` inside the Cortex product monorepo. Prefer this clone URL for installs.
