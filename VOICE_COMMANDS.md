# Orbit Voice & Text Commands Reference

Powered by **Traya Yukti Core**

## Voice Controls
- **Push-to-talk hotkey:** Hold `Ctrl+Space` (or `Ctrl+Alt+Space` automatically when a CJK IME is installed), speak, and release.
- **Mic button:** Press and hold the circular microphone button in the Orbit tray popover; release when done.
- **Cancel while listening:** Press `Esc` while holding to discard audio without sending it.
- **Open popover:** Press `Ctrl+Shift+Space`.
- **Emergency stop (all modes):** Press `Esc` twice within `1.0 s` to halt active commands, clear audio, release held keys/mouse buttons, and cancel pending confirmations.

## Instant Commands (`src/freefall/instant.py`)
Matched locally before any AI model call (zero network latency):

| Command Pattern | Action |
|---|---|
| `open <app or folder>` | Opens the target app or user folder (e.g., `open Notepad`, `open Calculator`, `open Downloads`) |
| `scroll up` / `scroll down [N]` | Scrolls by `N` notches (default 3) at the pointer |
| `scroll down a page` / `scroll up half a page` / `page down` / `page up` | Page-relative scrolling (85% frame height) |
| `again` / `a little more` | Repeats the previous scroll within 15 seconds (`a little more` uses half distance) |
| `another page` / `one more page` | Repeats the previous page scroll (or scrolls one page down) |
| `next tab` / `previous tab` | Sends `ctrl+tab` / `ctrl+shift+tab` |
| `zoom in` / `zoom out` | Sends `ctrl+=` / `ctrl+-` |
| `press <key chord>` | Presses the validated shortcut chord |
| `click` / `double click` / `right click` | Clicks at the current pointer coordinates |
| `type <text>` | Types the specified text into the active control |

## Natural Language AI Tasks
When an instruction is not matched by an instant command (e.g., `"Explain what is on my screen"`, `"Show me where the search button is"`, `"Scroll to the bottom and find Settings"`), Orbit routes it with the active screen context and UI Automation elements to the selected model.

## Speech Languages Supported (`clients/ui-core/src/settings.rs`)
Configurable in **Settings → Voice**:
- Detect automatically (`""`)
- English (`en`)
- English (India) (`en-IN`)
- Telugu (`te`)
- Hindi (`hi`)
- Spanish (`es`), French (`fr`), German (`de`), Portuguese (Brazil) (`pt`), Arabic (`ar`), Chinese (`zh`), Japanese (`ja`), Korean (`ko`), Russian (`ru`)

> Language accuracy depends on the selected STT engine (OpenAI Whisper vs. optional local ONNX ASR models) and user microphone clarity.
