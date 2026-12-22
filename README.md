<div align="center">
  <img src="./assets/logo-circle.png" alt="DDLC Desktop logo" height="230" />
  <h1>DDLC Desktop</h1>
  <p>Ever wondered what it would be like to have your own DDLC character on your desktop? Well now you can!</p>
  <p>
    <a href="https://discord.gg/ffYpaKHXyq"><img src="https://img.shields.io/discord/1576612714686447737?label=discord&logo=discord&logoColor=white&color=5865F2" alt="Discord"></a>
    <a href="https://github.com/swzldev/DDLCDesktop/actions/workflows/release.yml"><img src="https://github.com/swzldev/DDLCDesktop/actions/workflows/release.yml/badge.svg" alt="Build status"></a>
    <a href="https://github.com/swzldev/DDLCDesktop/releases/latest"><img src="https://img.shields.io/github/v/release/swzldev/DDLCDesktop" alt="Latest release"></a>
    <a href="https://github.com/swzldev/DDLCDesktop/releases"><img src="https://img.shields.io/github/downloads/swzldev/DDLCDesktop/total" alt="Downloads"></a>
    <a href="LICENSE.txt"><img src="https://img.shields.io/github/license/swzldev/DDLCDesktop" alt="License"></a>
  </p>

  <p>
    <a href="https://discord.gg/ffYpaKHXyq">Discord</a> |
    <a href="#features">Features</a> |
    <a href="#installation">Installation</a> |
    <a href="#controls">Controls</a> |
    <a href="#faq">FAQ</a> |
    <a href="#issues">Issues</a> |
    <a href="#changelog">Changelog</a> |
    <a href="#contributing">Contributing</a> |
    <a href="#license">License</a>
  </p>
</div>

> [!IMPORTANT]
> Disclaimer: This is an unofficial, fan-made application and is not affiliated with, endorsed by, or approved by Team Salvato.
> *Doki Doki Literature Club* and all related characters, assets, and trademarks are © Team Salvato.
> This application does not include or distribute any copyrighted assets. Users must own a legitimate copy of Doki Doki Literature Club and provide their own game files.

## Features
- An interactive DDLC character that sits on your desktop and talks to you.
- Real AI interactions using the `v1/responses` (OpenAI) API request format.
- Respond to them with real messages or by choosing from a set of 1-4 options similar to the game.
- They remember things about you between conversations, and can write you a poem from words you pick.
- They sometimes start talking on their own, and other club members drop by to visit, even while you're chatting.
- Replies appear while they're being written, and free models back each other up when one is busy.

The [guide](docs/GUIDE.md) explains how these work, what is sent where, and how to work on the code.

## Installation
As of v2.0.0, installation is super simple and only takes a few steps.

1) Download the latest release of the installer [here](https://github.com/swzldev/DDLCDesktop/releases). (You'll want the one called DDLCDesktop-OfflineInstaller-vX.X.X-x64.exe)
2) Run the installer -- you may need to disable your antivirus, don't worry, it's completely safe, it only appears because the application is not signed. Signing it would cost me [upwards of £500 a year](https://www.digicert.com/signing/code-signing-certificates#code_signing_key_locker).
3) Follow the instructions on screen, make sure you download it to an appropriate path, the default is usually fine, but you should be careful about putting it into any restricted folders such as Program Files or OneDrive -- many people have had issues due to this.

### Models
The model you choose has a big impact on how the character behaves. Not all models work effectively, and some can cause crashes if used outside their intended purpose (e.g., using a model designed for coding/reasoning/image generation). Below are some models that have been tested and work well. (Model names may differ depending on your chosen API.)

#### OpenRouter
- `"prime-intellect/intellect-4:free"` - The default. Free, but shared by everyone, so it is often busy: the app then asks other free models by itself.
- `"~z-ai/glm-latest:free"` - Another good free model, and the first one asked when the default is busy.
- `"openai/gpt-4o-mini"` - Good general purpose model, cheap and effective.
- `"openai/gpt-4.1"` - My personal favourite, realistic responses but slightly more expensive.

#### OpenAI
- `"gpt-4o-mini"` - Good general purpose model, cheap and effective.
- `"gpt-4.1"` - My personal favourite, realistic responses but slightly more expensive.

> [!TIP]
> If you've found a model that works well, please let me know on the discord so I can update the documentation!

### Backup keys
OpenRouter's free models are often full. Under Settings -> API -> Backup keys you can add a free [Gemini](https://aistudio.google.com/apikey) or [Groq](https://console.groq.com/keys) key, and those services are asked when the free models can't answer. They are only used while a free (`:free`) OpenRouter model is selected. Your messages then go to that service too.

### Custom endpoints
If you want to use a local LLM server or other OpenAI-compatible API, set `"api": "custom"` and configure your endpoint URL via the in-app Settings menu (Settings -> API -> Endpoint). The following software has been tested:

- **LM Studio** - Set endpoint to `http://localhost:1234/v1/responses`
- **Ollama** - With OpenAI compatibility layer
- **Text Generation WebUI** - With OpenAI API extension

> [!IMPORTANT]
> Custom endpoints must be OpenAI API compatible and support the `/v1/responses` endpoint format. Make sure to include the full URL path in your endpoint configuration.

> [!TIP]
> Some local servers don't require an API key. In that case, you can leave the API Key field empty or enter any placeholder value.

### Characters
- `"monika"` - Monika (default)
- `"yuri"` - Yuri
- `"natsuki"` - Natsuki
- `"sayori"` - Sayori

### Behaviour presets
#### Monika
- `"postgame"` - Post-game Monika (default)
- `"romantic"` - Monika acts more flirty and romantic
- `"confident"` - Monika acts more confident
- `"obsessive"` - Monika acts more crazy, confident and obsessive
- `"shy"` - Monika acts more shy and playful

#### Yuri
- `"postgame"` - Post-game Yuri (default)
- `"romantic"` - Yuri acts more romantic (similar to act 1)
- `"obsessive"` - Yuri acts more crazy and obsessive (similar to act 2)
- `"shy"` - Yuri acts more shy and hesitant

#### Natsuki
- `"postgame"` - Post-game Natsuki (default)
- `"romantic"` - Natsuki acts more romantic but tries to hide it
- `"hurt"` - Natsuki acts more hurt/abandoned (kind of similar to act 2)
- `"playful"` - Natsuki acts more playful and relaxed (similar to her baking hangout before the festival)

#### Sayori
- `"postgame"` - Postgame Sayori (default)
- `"depressed"` - Sayori acts more melancholy and sad (similar to the end of act 1)
- `"happy"` - Sayori acts more happy and bubbly (similar to the start of act 1)
- `"romantic"` - Sayori acts romantic
- `"obsessive"` - Sayori acts more obsessive and condident (like the end of act 4)

> [!TIP]
> Make sure you type everything into the config in lowercase exactly how it's written above - it's case sensitive!

> [!TIP]
> Stuck? Join the [discord](https://discord.gg/ffYpaKHXyq) (In there you can also find a YouTube tutorial that goes through everything in detail).

## Controls
The controls are made up of a number of events that the character listens for:

### Application interactions
- **Opening the app:** Opening the app prompts the chosen character to start a conversation.
- **Clicking them:** Clicking them when they're not speaking prompts them to begin a conversation. Whilst in a conversation, clicking moves to the next sentence.
- **Closing the app:** Press the **Close** button at the bottom of the dialogue box. The character will be notified when you close their window and the next time you open them they won't have forgotten.

### User interactions
- **Responding to them:** After a conversation finishes, they may give up to 4 options you can reply with by pressing it's corresponding button. You can also press the **Input Mode** button to switch to custom mode and write your own reply. Whilst in custom mode, you can press the **Input Mode** button to toggle back to choice mode.
- **Poem:** Pick eight words, one at a time, and they write a poem with them.
- **Quiet:** Another club member visits every 30-60 minutes, and they may speak up on their own after 20-60 quiet minutes. Neither happens during full-screen apps or while you're away from the computer. Turn on **Quiet** to stop it altogether (it is on by default with models that cost money).
- **Scrolling the buttons:** If the buttons don't all fit, use the mouse wheel or the arrows at either end.

### Resetting conversations
By default, the app caches previous conversations and interactions to provide context and a more immersive experience. If you want to reset the conversation history, click the **Reset** button in the textbox and confirm. What they remember about you is kept separately: clear it with Settings -> User -> Forget memories.

> [!TIP]
> You can also manually delete the file `character_state.json` generated after the app closes. NOTE: As of v3.0.0, this no longer works, and is also not recommended, since the reset button rarely breaks now.

> [!TIP]
> You can disable conversation history by setting the `"message_history_size"` field in `config.json` to 0 (not recommended). A lower value sends less of the conversation, which reduces the cost per interaction with paid models.

## FAQ

### Does this program cost money?
It depends on the API your using:
- **OpenAI** is always paid and requires OpenAI usage credits, which you can get [here](https://platform.openai.com/).
- **OpenRouter** offers both free, and paid models, however the free models always tend to be a little janky and have weird limits on how much they can be used. A list of openrouter models can be found [here](https://openrouter.ai/models), filtering by free is a good way to check for free models (they rotate a lot). **OpenRouter** also give you a 1$ allowance, so you can try paid models even if you haven't bought any credits, but it also can be weird sometimes. I recommend buying credits for the best experience.
- If you're using your own local model, it's generally free, since you're providing the backend yourself.

### Monika keeps giving me API errors like 'User not found'
This is a common error, and it usually means your OpenRouter API key is bad. Try a new one, change the model, or even create a new account. Unfortunately, this error is super generic and I haven't really found a single unified fix for it, the best you can do is mess around.

## Issues
If you encounter any issues, please do one of the following:

- Read through the known issues below.
- Join the Discord and report it in the `#bug-report` channel (preferred — I'm most active there and can often help with troubleshooting).
- Open an issue on the [GitHub issues page](https://github.com/swzldev/DDLCDesktop/issues).

When reporting a bug, please include as much information as possible: your `config.json` settings, API used, model used, and any error messages. As a minimum, upload `log.txt` (look through it first: replies that couldn't be read are logged in full) and a screenshot of the error (if applicable). After v3.0.0, these files are located at `%APPDATA%/DDLCDesktop/`, otherwise they should be next to the .exe file. If you can't find it, I'll happily help you out in the Discord.

### Known issues
- Some models may produce invalid outputs causing crashes. If this happens, try resetting or switching to a different model. This should prompt an in-app error where the character will tell you something has gone wrong, but you can also try resetting and see if that solves your issue.
- Stuck in a cycle of the character telling you the API response failed:
  - If it happens very quickly (the character only thinks for a second or two), your API key is likely invalid or out of credits.
  - If it happens after a longer period (10+ seconds), the model may be producing invalid outputs causing crashes. Try switching to a different model or resetting using the **Reset** button.
- 'User not found' is a very common issue and is usually caused by a bad API key or no available credits. Try reentering your API key or switching to a paid model.

## Changelog

### [Unreleased]
#### New
- Replies are streamed: the character starts talking while the rest is still being written.
- When a free OpenRouter model is busy or silent, others are asked right away, and the first to answer wins. Models that failed are left out until they work again.
- A reply that breaks off halfway is finished by another model.
- Models that think before they answer are waited for, as long as they are thinking.
- Optional Gemini and Groq keys as backups (Settings -> API -> Backup keys).
- Replies are no longer kept to 5-10 lines, and far more of the conversation is sent along.
- Characters remember lasting facts about you, even after a reset.
- The poem game.
- Characters start conversations on their own, and other club members visit. The Quiet button turns both off.
- A [guide](docs/GUIDE.md) to the features, privacy and the code.
- New poses and expressions from the game's own sprites: Yuri turned aside, Natsuki with her arms crossed or looking away (nine faces, including crying), Sayori tapping her fingertips together, and Monika leaning forward.
- Reset asks before it deletes the conversation.
- In-character lines when no model can answer, instead of an error. What you typed is kept.
- Less memory is used for sprites, earlier looks are redrawn faster, and nothing keeps running behind a popup or the settings.
#### Fixed
- A history or memory file that can't be read is set aside instead of being overwritten with an empty one, and so is a broken `config.json`.
- Going through setup again no longer deletes every conversation.
- The character no longer gets stuck on "..." after a failed key or model check.
- A message is back in the text field after an error, and one mistake in a reply no longer loses the rest of it.
- Yuri's casual jumper is no longer cut off at the neck.
- Discord presence comes back after Discord restarts, and a song that can't be played is skipped.
- Long input without spaces, such as Chinese or Japanese, scrolls.
- Account ids and API keys are hidden in `log.txt`.
- The window stands on the taskbar instead of behind it, stays on the monitor it was dragged to, and always returns to its right size.
- Starting the app twice shows the running copy, instead of two overwriting each other's history.
- Long popup messages no longer run into their buttons, and long input scrolls.

### [3.1.0]
#### New
- Background music: DDLC's soundtrack plays in the background, with a Music page in the main menu (play/pause, previous, next, shuffle, on/off and volume). It carries on from the last song played.
- UI sound effects when hovering over and clicking buttons, with an Audio settings page for sound effects and music volume.
- API keys and models are checked when they're entered, in settings and during setup, with a clear message when one doesn't work.
- A "Skip setup" button, a Music on/off button during setup, and an "OpenRouter model list" button when choosing a model.
- Replies use structured output (a JSON schema) on APIs and models that support it, so far fewer replies fail to parse.
- Shorter replies (5-10 lines) and an improved prompt, including a proper Obsessive preset for Sayori (it was a copy of her Romantic one).
#### Fixed
- The window no longer stays the wrong size and cuts off the character and textbox when the character resizes.
- Thin lines between the character's head and the two halves of her body are gone.
- Slow local and thinking models no longer time out after 30 seconds.
- Non-English languages no longer confuse models with a rule against accented characters.
- A warning popup when Custom API mode is chosen with no endpoint set.
- GitHub rate limits on the automatic update check are ignored instead of showing an error.
- Updated the Discord invite link.

### [3.0.0]
#### New
- The main app and updater have been completely rebuilt from the ground up in Rust, fixing a ton of memory safety issues and minor bugs that arise from my lack of C++ knowledge when building the original version of this app.
- Choices are now displayed as DDLC-style buttons rather than the previous text with number keys (though number keys still work).
- Updates now happen in the background, with a dedicated 'Updates' settings tab where you can configure various update options like enabling pre-releases and disabling updates alltogether.
- Improved the updater with a progress bar, update corruption recovery, and SHA-256 checks on downloads for extra safety.
- Added support for using the Windows Credential Manager to avoid storing API keys as plain text in the config.
- Added a disclaimer in the installer and when starting up the app to comply with the Salvato's IP Guidelines.
- Added a discord button in the app, as well as a popup that opens the discord link in browser rather than forcing users to type the link manually (also updated to the new discord link).
- Improved CPU-usage when idle.
- Improved the appearance of text outlines (they're now coloured more accurately and prioritize using paths that make it a LOT sharper and closer to the game).
- Text input has been massively overhauled to handle shortcuts (Ctrl+C, Ctrl+V, Ctrl+X, etc), highlighting, word deletion, cursor movement, and more.
- Moved app persistance data into `%APPDATA%/DDLCDesktop` allowing for administrator-folder installations as well as deletion and reinstallation without losing configuration.
- The installer now only asks for elevation when necessary (e.g. when installing into an admin folder).
- Removed the `install DDLC fonts` option from the installer as the app now loads fonts directly instead of depending on it being installed system-wide (a benefit of using a more modern rendering API).
#### Fixed
- Reset now works when a reply is pending and cancels it.
- Unicode input & output now works, which means this app now supports even more languages such as Japanese, Chinese, etc and emojis without breaking.
- Token limit of 0 means unlimited, and conversation_history of 0 disables history.
- Update check runs in the background rather than blocking the main app.
- Run on boot is fixed.
- Missing sprites fallback to closest matches to avoid crashes.
- Updater now waits for the correct process to exit which the old one didn't.
- Updater rolls back if updates fail or get corrupted.
- `Updater check` returns that there are errors (err code 2) instead of reporting "no update available" (err code 1).
- Updater compares versions properly (before `2.1.0-beta` would've been considered newer than `2.1.0`).
- Fixed some installer stuff with permissions and shortcut creation even on failure.
- A ton of other minor bugs.

### [2.1.0]
#### Added
- Added run on boot and run in background settings under the new "general" settings tab.
- Added a system tray icon to allow the app to be "minimised".
- Added an 'auto speed' setting under settings > general.
- Added an uninstaller that automatically deletes the app and carries out any additional cleanup.
- Added discord rich presence support.
#### Fixed
- Fixed a bug where non-ascii characters could be pasted since there was no character validation.
- Fixed the installer sometimes setting the install path to OneDrive if folder redirection is enabled.
- Fixed the installer having the wrong title + description on the install page.
#### Changed
- Redesigned the message history system to be character-specific, this means each character holds their own history and removes the need to reset context when switching characters.
- Improved the error output system - it now prints the actual error message (if present) within the story, the story is also much shorter and consistent across all error types.
- Redesigned the button system to be more robust and allow for additional button types such as "number buttons" in place of sliders etc.
- Installer default install path is now C:/Users/<user>/AppData/roaming/.
- Installer now attempts to locate DDLC game directory if installed on Steam.
- General Installer improvements.
- Changed the start menu and desktop shortcut names to "DDLC Desktop" from "DDLCDesktop", note this may cause duplicates if you've used the old installer before.
- Trimmed the entered API key which may help prevent pasting extra whitespace/newlines which can bug out.

### [2.0.0]
#### Added
- Added an updater project that is able to automatically download new versions as and when they release.
- Added an installer project that makes installation much easier & auto-extracts game assets.
- Added a max_tokens entry to the config along with it's in-app setting under API > Token Limit.
#### Fixed
- Fixed some memory leak issues with the input handling system.
- Fixed a bug where interactions would still occur whilst in a popup.
#### Changed
- Improved the input handling system which should now be more stable.
- Changed the 'Close' button to be 'Quit' and removed it from certain parts like in settings.
- Improved some error messages.

### 1.1.1 [25/01/2026]
- Added support for custom endpoints (local LLM servers, etc.)
- Improved the error message for bad API responses to be less ambiguous and confusing.

### 1.1.0 [20/01/2026]
- Added support for each characters "casual" outfit varients.
- Improved character sizing and positioning (it's now more consistent, and more restricted, also works on monitors other than 1080p)
- Allowed support for other languages.
- Fixed text rendering so it shouldn't have any more weird characters in sentences and stuff.
- Fixed a bug where clicking the buttons would also count as clicking the character.
- Fixed a bug where there was a small 1-2px gap between the characters heads and bodies.
- Added the ability to drag them around.
- Added custom pronoun support.
- Fixed a bug where some models would wrap the json data in code fences.
- Fixed a bug where it would crash when changing to a character that doesnt support the current pose/expression.
- The textbox no longer disappears if theyre not saying anything, which previously prevented access to any of the buttons such as "close".
- All config.json options are now built-in to the app under the "settings" button.
- Adding interactive setup if on a fresh installation.

### 1.0.0 [11/01/2026]
- Added support for custom inputs.
- Added OpenRouter API support.
- Added error message stories (essentially built-in stories that will play if an error occurs)
- Added a dedicated reset button.
- Removed broken Yuri expressions.
- Fixed a bug where the app wouldn't close fully if you closed it whilst it was thinking (displaying "...") - for some reason a lot of people thought this was suspicious so its fixed now.

### 1.0.0-beta [09/01/2026]
- Fixed Natsuki and Sayori not having a name.
- Fixed some Yuri head sprite names being incorrect.
- Fixed the window click through bug, now you are only able to click Monika and anywhere else will pass through.
- Improved stroke rendering - it's now much cleaner at bigger font sizes and replicates the game much more closely.
- Removed old escape to close bind in place of a new "close" button.

### 1.0.0-alpha [07/01/2026]
- The characters are now able to move freely around the desktop and resize themselves.
- Fixed a bug where the system prompt was erased causing crashes.
- Fixed a crash that would happen with models that return multiple outputs.
- Added partial support for other characters: Yuri, Natsuki and Sayori.
- Added a ton of error checking and fallbacks to prevent some crashes and improve stability.
- Many improvements to the system prompts for a more realistic experience.

### 0.2.0 [05/01/2026]
- Added multiple behaviour presets for Monika.
- Added fallbacks for when the AI generates bad character poses/expressions to prevent crashes.
- Fixed various bugs and improved stability.

## Contributing
This application is written pretty poorly (I made it in a single day), so I'll likely accept most contributions — feel free to jump in.

## License
MIT license — feel free to do whatever you want with it. I made this as a fun side project.
