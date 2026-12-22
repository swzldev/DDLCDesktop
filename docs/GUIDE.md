# DDLC Desktop guide

How the newer features work, what is sent where, and how to work on the code. For installing and the basic controls, see the [README](../README.md).

- [Choosing models](#choosing-models)
- [What characters do on their own](#what-characters-do-on-their-own)
- [Memory and history](#memory-and-history)
- [The poem game](#the-poem-game)
- [Expressions, poses and outfits](#expressions-poses-and-outfits)
- [Privacy and security](#privacy-and-security)
- [Troubleshooting](#troubleshooting)
- [Working on the code](#working-on-the-code)

## Choosing models

With a free OpenRouter model (its name ends in `:free`), a busy model doesn't stop the conversation:

1. The chosen model is asked first.
2. If it fails, the next one is asked at once. If it stays silent, the next one is asked as well, and the first to answer is used. How long it gets depends on how quick it was last time: from under a second to about four seconds.
3. If all of them are busy, the list is gone through again, up to four times.
4. Models that failed are left out for a while. A tiny test request checks when they are back, except for the Gemini models with very few free requests.
5. If a reply breaks off halfway, the models are asked for the rest, and the character carries on where she stopped.

Even so, a reply can take 10 to 20 seconds or more when nearly every free model is full.

The order is: your model, Intellect 4, the latest GLM, Gemini and Groq (if you added their keys), Gemma 4, and finally OpenRouter's own free router.

A paid model, OpenAI or a custom endpoint is never swapped for another one.

### Backup keys

Under **Settings -> API -> Backup keys** you can add free keys for two more services:

| Service | Get a key | Good to know |
|---|---|---|
| Gemini | [aistudio.google.com/apikey](https://aistudio.google.com/apikey) | Three models are used. The one asked first has the most room; the other two allow about 20 free requests a day. |
| Groq | [console.groq.com/keys](https://console.groq.com/keys) | Very fast, but with small limits, so it gets a shorter history. |

To remove a key, open it again, press **Clear** and then **Submit**.

## What characters do on their own

- **Visitors:** every 30 to 60 minutes another club member drops by and the two of them talk. Chatting doesn't put this off, but nobody walks in within 45 seconds of a new turn, so there is time to read the reply.
- **Starting a conversation:** after 20 to 60 minutes without a message, the character may start talking.

If you don't answer, the next time takes longer, up to eight times as long. Once you do, it goes back to normal. An attempt that failed because no model could answer doesn't count.

Neither happens while:

- **Quiet** is on
- something is full screen, such as a game or a film
- you haven't touched the mouse or keyboard for 10 minutes
- you are typing a message, or a settings page is open

If the app is hidden in the tray, the window comes back without taking the keyboard from what you are doing.

Each of these uses a request. That is why **Quiet** starts out on, and turns itself on when you switch, if you use a paid model, OpenAI or a custom endpoint. Turn it off if you want them to speak up anyway.

## Memory and history

- **History** is the conversation itself, kept for each character. **Reset** clears it, after asking whether you are sure.
- **Memory** is a list of up to 200 short facts about you that a character chose to keep. It outlasts a reset. Clear it for every character with **Settings -> User -> Forget memories**.

With free models, up to about 200,000 characters of history are sent, and about 24,000 otherwise, to limit the cost and to fit local models. `message_history_size` in `config.json` limits it further (0 sends none).

If one of these files, or `config.json`, can't be read, it is kept as a copy ending in `.bak` and the app starts with a new one. If a history or memory file can't even be moved, for example because another program has it open, the app leaves it alone and saves nothing to it until the next start.

## The poem game

Press **Poem**, pick eight words one at a time, and the character writes a poem with them. "Never mind" goes back to the conversation.

## Expressions, poses and outfits

For every line, the model picks an expression and a pose from the character's own list, and the app builds the picture from the game's sprites. Some poses are special:

| Character | Pose | Good to know |
|---|---|---|
| Monika | Leaning forward | Two faces, painted into the picture; the closest one is used. |
| Yuri | Turned aside, playing with her hair | Five faces of its own. |
| Natsuki | Arms crossed | Both outfits. Her nine turned-away faces, including crying, go with the other poses. |
| Sayori | Tapping her fingertips together | Four faces, painted into the picture. Uniform only: in casual clothes she raises her hands instead. |

The game's glitched, bloody and horror sprites are left out on purpose.

## Privacy and security

**What leaves your computer.** Each message is sent to the AI service together with the character's instructions, your name and pronouns as set in the app, the recent history and what the character remembers about you. With backup keys, the same goes to Gemini or Groq when they are asked. Don't tell a character anything you wouldn't give those services. Free services may use what you send to improve their products: check their terms.

**API keys** are kept in the Windows Credential Manager, not in a file, and each key is only sent to its own service. If the Credential Manager can't be used, the main key stays in `config.json`. The uninstaller removes all of them.

**On your computer**, in `%APPDATA%\DDLCDesktop`:

| File | What is in it |
|---|---|
| `config.json` | Your settings |
| `data\chat_sessions.json` | Your conversations, not encrypted |
| `data\memories.json` | What characters remember about you, not encrypted |
| `log.txt` | Errors and technical details |

**Before you share `log.txt`:** API keys and account ids are hidden, but replies that couldn't be read are logged in full, so look through it first. Never share a key. If one gets out, delete it on the service's website and make a new one.

## Troubleshooting

- **The character says they lost their train of thought:** no model could answer. What you typed is still there: click on and send it again in a minute.
- **It happens all day:** the day's free requests may be used up. **Settings -> API** shows how many OpenRouter requests are left. A backup key helps.
- **They never speak up on their own, and nobody visits:** check that **Quiet** is off, and that nothing is full screen.
- **Your conversations or settings are gone:** look for a file ending in `.bak` next to the original (see [Memory and history](#memory-and-history)). Quit the app before you put it back.
- **An error came up and your message is gone:** after the error it is back in the text field.
- **Some buttons are missing:** scroll with the mouse wheel over the window, or use the arrows at either end of the row.
- **Starting the app does nothing:** it is already running, and the running copy comes to the front.

## Working on the code

The app is in `DDLCDesktop`, written in Rust. You need the game's assets, which the installer extracts from your own copy of DDLC; they are not in this repository.

```powershell
cd DDLCDesktop
cargo test
$env:DDLC_DESKTOP_ROOT = "C:\path\to\an\installed\DDLCDesktop"
$env:DDLC_DESKTOP_DATA = "$env:TEMP\ddlc-dev"
cargo run
```

`DDLC_DESKTOP_DATA` keeps your real chats and settings out of it. API keys still come from the Credential Manager. Quit the installed app first, as only one copy runs at a time.

| Where | What |
|---|---|
| `src/ai/request.rs` | What is sent, and which models are asked in which order |
| `src/ai/client.rs` | Asking them: racing, resting, streaming, finishing broken-off replies |
| `src/ai/response.rs` | Turning replies into lines |
| `src/controller/` | The conversation, menus and settings |
| `src/history/` | Conversations and memories on disk |
| `src/character/` | Prompts, expressions and poses |
| `src/story.rs` | Built-in lines, including the ones for when nobody answers |
| `src/ui/`, `src/render/`, `src/platform/` | Layout, drawing and the window |

To add an expression or pose, add it to the character's table in `src/character/profile.rs`: the prompt and the reply format follow from it. A pose drawn as one picture instead of two halves also needs a case in `src/ui/sprites.rs`. With the game's images in `assets/images` next to the app's folder, a test checks that every combination has its files.
