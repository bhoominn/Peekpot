# Peekpot

<p align="center"><img src="docs/icon.png" width="96" alt="Peekpot"></p>

A tiny Windows tray app that measures how much of your day you spend watching an AI coding agent run.

<p align="center">
  <img src="docs/preview-dark.png" width="400" alt="Peekpot, dark glass">
  <img src="docs/preview-light.png" width="400" alt="Peekpot, light glass">
</p>

The flyout is frosted acrylic on Windows 11 (it blurs whatever is behind it), follows your light or dark theme, and the pot in the weekly card fills with the week's buckets, with live waves and steam while an agent runs. On builds without the acrylic backdrop it falls back to a solid panel.

Written in Rust, one small exe, no dependencies. Nothing leaves your PC.

It watches two things: whether Claude Code or Codex is in the middle of a turn, and whether you're using the keyboard or mouse. Every 15 seconds it puts the moment into one of five buckets:

| Bucket | Rule |
|---|---|
| **Watching the agent** | An agent is running, and you're either idle (no input for a minute) or in the app the agent runs in. |
| **Waiting on you** | An agent has stopped to ask you something: a permission prompt or a question you haven't answered. |
| **Working alongside** | An agent is running, and you've used the keyboard or mouse in the last minute in another app. |
| **Working solo** | You're at your PC and no agent is running. |
| **Away** | Your screen is locked or off, or you haven't touched the keyboard or mouse for 5 minutes. |

Agents *run*, you *work*: **watching is time when an agent was running and you weren't doing anything else.** The rule is `classify` in [src/rule.rs](src/rule.rs). A day runs from 5 AM to 5 AM.

## How it works on Windows

- **Agent turns** come from the session logs both agents already write: `%USERPROFILE%\.claude\projects\**\*.jsonl` and `%USERPROFILE%\.codex\sessions\**\*.jsonl` ([src/logs.rs](src/logs.rs)). A turn counts as running until its last message is answered or goes quiet for 5 minutes; subagent logs are folded into their parent session, and permission prompts are inferred from tool calls left pending (see `waits_on_you`).
- **Your input**: `GetLastInputInfo` (seconds since the last input, never what you typed). **Locked screen**: the secure desktop can't be opened, or the display is off. **Front app**: the process that owns the foreground window.
- **The app an agent runs in** is the first process up its parent chain that owns a window: the Claude desktop app, the Codex app, or the terminal you started it in (Windows Terminal, or a classic console via `conhost.exe`).
- **A running shell command vs. a permission prompt**: a started command shows up as a new child of the session's `claude.exe`; a prompt doesn't. The session's process is found by its working directory, read from the process block.
- **Keep PC Awake While Agents Run** uses `SetThreadExecutionState` (the screen can still turn off and lock). On by default.
- **Open at Login** writes `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.

## Using it

The pot sits in the notification area, and steams (orange) while an agent runs. Hover for today's watching time. **Left-click** for the flyout (today by bucket, and the pot for the last 7 days); Open at login, Keep awake and Quit are switches along its bottom edge.

**Right-click** the icon for the menu:

| Item | What it does |
|---|---|
| Open Peekpot | Opens the flyout (same as left-click). |
| Settings… | Opens the Settings window. |
| Pause tracking | For 15 minutes, 1 hour, or until you resume. Nothing is recorded while paused, keep-awake is released and the icon dims. |
| Open at Login, Keep PC Awake | Quick toggles (also in Settings). |
| Quit Peekpot | |

Windows 11 hides new tray icons: open the **^** overflow and drag the pot onto the taskbar to keep it visible.

## Settings

<p align="center">
  <img src="docs/settings-dark.png" width="330" alt="Settings, dark">
  <img src="docs/settings-light.png" width="330" alt="Settings, light">
</p>

Settings opens from the tray menu in its own glass window (drag it by the header; Esc or the back arrow closes it). Changes apply immediately and are saved to `%APPDATA%\Peekpot\settings.json`.

- **Appearance:** Theme (System, Dark, Light), Glass (Clear, Smoked), Size (Compact, Roomy).
- **Tracking:** which agents to watch, how long without input counts as away (3, 5 or 10 minutes), and when a day starts (midnight, 3, 5 or 6 AM).
- **App:** Open at login, Keep PC awake, and whether the tray tooltip shows today's time.
- **Data:** open the history folder, move it somewhere else, export every day as a CSV, or clear all history (asks first).
- **Help:** a plain-words explanation of the five buckets, a link to the project and to feedback, and Reset to defaults.

## Privacy

- No network code, accounts, analytics or tracking.
- It reads: seconds since your last input (a number), the front app's process name, the process list, and the end of recently written agent logs (nothing is kept).
- It writes `%APPDATA%\Peekpot\history.json` (seconds per bucket per day; the folder can be changed in Settings) and `settings.json`. Delete them to start over.
- No special permissions.

## Build

Needs Rust. The repo pins the GNU toolchain (`rust-toolchain.toml`) because it builds with MinGW; to use MSVC instead, delete that file.

```powershell
cargo build --release
.\target\release\peekpot.exe
```

The exe is about 1.2 MB and has no dependencies (text is drawn with the Segoe UI fonts already on Windows). Embedding the icon needs `windres` (MinGW) or `rc` (Windows SDK); without one the build still succeeds, just without the icon.

## Check what it sees

The app has no console, so run these from a terminal (output appears there):

```powershell
.\target\release\peekpot.exe --now        # what it sees right now, and why
.\target\release\peekpot.exe --trace      # print every sample (quit the tray app first)
.\target\release\peekpot.exe --preview docs --demo  # render the flyout (light and dark) with sample data; drop --demo for your real data
.\target\release\peekpot.exe --icon assets\peekpot.ico
.\target\release\peekpot.exe --open       # start and open the flyout, and keep it up (handy for screenshots)
.\target\release\peekpot.exe --settings   # start and open the Settings window
```

## Known limits

- **Idle doesn't mean absent.** Staring at a progress bar and staring out the window look the same, which is why five quiet minutes count as Away.
- **Waiting on you only covers Claude Code.** Codex doesn't log its approval prompts, so a Codex prompt counts as running for up to 5 minutes.
- **Same app, different session:** typing a prompt into another session in the agent's own app counts as watching.
- Only Claude Code and Codex are recognised. Windows 10 and 11, 64-bit.

## License

[MIT](LICENSE).
