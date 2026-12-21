# DDLC Desktop guide

How the newer features work, what is sent where, and how to work on the code. For installing and the basic controls, see the [README](../README.md).

- [Choosing models](#choosing-models)
- [What characters do on their own](#what-characters-do-on-their-own)
- [Memory and history](#memory-and-history)
- [The poem game](#the-poem-game)
- [Privacy and security](#privacy-and-security)
- [Troubleshooting](#troubleshooting)
- [Working on the code](#working-on-the-code)

## Choosing models

With a free OpenRouter model (its name ends in `:free`), a busy model doesn't stop the conversation:

1. The chosen model is asked first.
2. If it fails, the next one is asked at once. If it has not started answering after about two seconds, the next one is asked as well, and the first to answer is used. Models that were quick last time get less time.
3. If all of them are busy, the list is gone through again, up to four times.
4. Models that failed are left out for a while. A tiny test request checks when they are back.
5. If a reply breaks off halfway, another model is asked for the rest.

The order is: your model, Intellect 4, the latest GLM, Gemini and Groq (if you added their keys), Gemma 4, and finally OpenRouter's own free router.

A paid model, OpenAI or a custom endpoint is never swapped for another one.

### Backup keys

Under **Settings -> API -> Backup keys** you can add free keys for two more services:

| Service | Get a key | Good to know |
|---|---|---|
| Gemini | [aistudio.google.com/apikey](https://aistudio.google.com/apikey) | The best models allow only a few requests a day for free. |
| Groq | [console.groq.com/keys](https://console.groq.com/keys) | Very fast, but with small limits, so it gets a shorter history. |

To remove a key, open it again, press **Clear** and then **Submit**.

## What characters do on their own

After 20 to 60 minutes without a message, the character may start talking. About one time in four, another club member drops by instead and the two of them talk. If you don't answer, the next time takes longer.

This never happens while:

- **Quiet** is on
- something is full screen, such as a game or a film
- you haven't touched the mouse or keyboard for 10 minutes
- you are typing a message, or a settings page is open

If the app is hidden in the tray, the window comes back without taking the keyboard from what you are doing.

Each of these uses a request. That is why **Quiet** starts out on, and turns itself on when you switch, if you use a paid model, OpenAI or a custom endpoint. Turn it off if you want them to speak up anyway.

## Memory and history

- **History** is the conversation itself, kept for each character. **Reset** clears it.
- **Memory** is a list of up to 200 short facts about you that a character chose to keep. It outlasts a reset. Clear it for every character with **Settings -> User -> Forget memories**.

With free models, up to about 200,000 characters of history are sent, and about 24,000 otherwise, to limit the cost and to fit local models. `message_history_size` in `config.json` limits it further (0 sends none).

## The poem game

Press **Poem**, pick eight words one at a time, and the character writes a poem with them. "Never mind" goes back to the conversation.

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
- **They never speak up on their own:** check that **Quiet** is off.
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

To add an expression or pose, add it to the character's table in `src/character/profile.rs`: the prompt and the reply format follow from it.
