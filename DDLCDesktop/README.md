# DDLC Desktop

The DDLCDesktop application, written in Rust. It replaces the original C++ version and looks
and behaves the same. The installer and uninstaller still work with it: same `assets/`
layout, `config.json`, `data/chat_sessions.json`, `manifest.json` and
`HKCU\...\Run\DDLCDesktop` value. Updates go through `../Updater/` (`Updater check` exits
with 1 when an update is available; `Updater upgrade --restart` installs it, in its own
console window, and relaunches the app).

## Build

```
cargo build --release
```

The binary is `target/release/DDLCDesktop.exe`. Put it in the install folder, next to `assets/`.
For development, set `DDLC_DESKTOP_ROOT` to a folder that contains `assets/` instead.

## Stack

| Concern   | Original                         | Rewrite                                            |
|-----------|----------------------------------|----------------------------------------------------|
| Window    | Win32 + DirectComposition        | `winit` (+ `UpdateLayeredWindow` on Windows)       |
| Drawing   | Direct2D / D3D11                 | `tiny-skia` (CPU), `image` for resampling          |
| Text      | DirectWrite + system-wide font   | `cosmic-text`, fonts loaded from `assets/gui/font` |
| HTTP / AI | libcurl on a hand-rolled thread  | `reqwest` on a `tokio` runtime, cancel on drop     |
| Discord   | Discord Social SDK               | `discord-rich-presence` (IPC) on its own thread    |
| Tray      | Shell_NotifyIcon                 | `tray-icon`                                        |

Fonts are no longer installed system-wide. The installer's "install fonts" option is now optional.

## Layout

```
src/
  app.rs          event loop, input -> controller, frame -> presenter
  controller/     all behaviour (state machine), no windowing or drawing
    scene.rs      typewriter, character look, window placement
    menu.rs       menus + button lists derived from state
    input.rs      text-entry fields
    choice.rs     in-game style choice menus (option buttons in front of the character)
    actions.rs    button actions
    setup.rs      first-run story and update prompt
  ui/             controller state -> declarative Frame + HitMap
  render/         Frame -> pixels (sprites, text, outlines)
  platform/       presenters (layered window on Windows, softbuffer elsewhere)
  ai/             request building, HTTP client, response parsing
  character/      character data, sprite tables, prompts
  history/        chat history trait + JSON implementation
  services/       presence, updater, autostart, clipboard
  config.rs story.rs paths.rs logging.rs tray.rs util.rs
```

How the parts connect:

- The controller never touches the window. It returns `ShellCommand`s instead.
- Buttons are plain data (`ButtonSpec { label, enabled, action }`), rebuilt from state every frame.
- Background work (AI requests, update checks, Discord) reports back over channels and wakes the event loop.
- The app uses no CPU while idle.

## Behaviour fixes compared to the C++ build

- The AI's `pose` field is now applied. Sayori's pose names match the prompt.
- `run_on_boot` is read and written under the same key.
- Paths no longer depend on the working directory, so run-on-boot works.
- A missing sprite falls back to the nearest available one instead of crashing.
- Reset works while a reply is pending and cancels the request.
- The startup update check no longer blocks the UI.
- A history size of 0 disables history. A token limit of 0 means unlimited.
- Network errors play the error story instead of failing silently.
- An API key is not required for custom endpoints.
- Unicode text input is supported.
- AI-suggested actions show as clickable DDLC-style choice buttons instead of a numbered
  list; the number keys still work as shortcuts while the window has focus.

## Known limitations

- Per-pixel click-through is implemented on Windows only. The non-Windows presenter builds but is untested.
- The crash minidump writer and the unfinished `character_vision` stub were not ported.
