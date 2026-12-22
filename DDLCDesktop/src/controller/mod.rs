//! The character's behaviour: conversation flow, menus, setup and error handling.
//!
//! The controller is UI-toolkit agnostic. The shell feeds it input ([`Controller::click`],
//! [`Controller::press`], key presses, [`Controller::tick`]) and reads back presentation
//! state ([`Controller::look`], [`Controller::dialogue`], [`Controller::buttons`],
//! [`Controller::choices`], [`Controller::stage`], [`Controller::popup`]) plus [`ShellCommand`]s such as "quit".
//!
//! The implementation is split by concern:
//! * `mod.rs`   – core conversation state machine
//! * `menu.rs`  – menus and button derivation
//! * `actions.rs` – what each button does
//! * `input.rs` – text entry and settings prompts
//! * `choice.rs` – in-game style choice menus
//! * `setup.rs` – first-run setup and update flow
//! * `api_check.rs` – checking an API key or model before it is saved
//! * `scene.rs` – presentation state (typewriter, sprites, window geometry)

mod actions;
mod api_check;
pub mod choice;
pub mod input;
pub mod menu;
mod music;
mod poem;
pub mod scene;
mod setup;

pub use menu::{ButtonAction, Menu, SettingsPage};
pub use scene::{Look, Stage, Typewriter};

use crate::ai::response::Style;
use crate::platform::Area;
use crate::ai::{AiClient, AiError, Interaction, Pending, PendingReply, Reply};
use crate::character::Character;
use crate::config::{ApiProvider, Config, ConfigStore, InputMode};
use crate::history::{MemoryStore, ChatEntry, HistoryRepository};
use crate::services::music::MusicPlayer;
use crate::services::updater::{UpdateCheck, Updater};
use crate::services::{
    self,
    presence::{PresenceService, PresenceState},
};
use crate::story::{self, Line};
use crate::text_edit::TextBuffer;
use crate::util::Waker;
use api_check::{ApiCheck, FailedCheck};
use choice::{ChoiceMenu, ChoicePurpose};
use input::TextInput;

/// What the conversation is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Idle,
    /// Waiting for the AI.
    Thinking,
    /// Playing through a script of lines.
    Talking,
    AwaitingChoice,
    AwaitingInput,
    AwaitingSettingsInput,
}

/// Requests from the controller to the application shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellCommand {
    Quit,
    HideWindow,
    /// Without taking the keyboard from whatever the user is doing.
    ShowWindow,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PopupKind {
    Message,
    ConfirmUpdate,
    /// The update check failed: retry or ignore it.
    UpdateFailed,
    ConfirmPreset(String),
    ConfirmForget,
    ConfirmReset,
    /// Offered after a scripted line: open the Discord server, then carry on.
    JoinDiscord,
    /// "Skip setup" was pressed: confirm it.
    SkipSetup,
    /// An API key or model didn't pass its check.
    CheckFailed(FailedCheck),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Popup {
    pub message: String,
    pub options: Vec<String>,
    kind: PopupKind,
}

/// External dependencies of the controller, created by the shell.
pub struct Services {
    pub config_store: ConfigStore,
    pub history: Box<dyn HistoryRepository>,
    pub memory: MemoryStore,
    pub ai: AiClient,
    pub presence: PresenceService,
    pub updater: Updater,
    pub music: MusicPlayer,
    pub waker: Waker,
}

pub struct Controller {
    config: Config,
    services: Services,
    pending_reply: Option<PendingReply>,
    /// An API key or model being checked before it is saved.
    api_check: Option<ApiCheck>,
    pending_quota: Option<Pending<Option<(u64, u64)>>>,
    /// OpenRouter's free requests: used today, and allowed per day.
    free_quota: Option<(u64, u64)>,
    update_check: Option<UpdateCheck>,
    /// The running check was asked for in settings, so "up to date" is worth saying.
    update_check_manual: bool,
    update_checked: bool,
    presence_start: i64,

    // presentation
    look: Look,
    dialogue: Typewriter,
    stage: Stage,
    popup: Option<Popup>,

    // conversation
    phase: Phase,
    menu: Menu,
    script: Vec<Line>,
    line_index: usize,
    actions: Vec<String>,
    recovering_from_error: bool,
    /// The user reached the last line while the reply is still streaming in: the next
    /// line is shown as soon as it arrives.
    waiting_for_line: bool,
    /// What the character is answering and the script before it: if no model has room, the
    /// conversation goes back to that instead of resetting.
    interrupted_turn: Option<(Interaction, Vec<Line>)>,
    /// Her last line was still on screen when that turn began.
    interrupted_line: bool,
    /// The club member visiting her at the moment.
    visitor: Option<Look>,
    /// When she next starts talking on her own, and how often in a row she did so without
    /// an answer.
    reach_out_at: std::time::Instant,
    unanswered: u32,
    /// When the next visitor comes: talking to her doesn't put it off.
    visit_at: std::time::Instant,
    /// A message that didn't get through, for the text field to start with.
    draft: String,
    /// Words picked so far while the poem game is on.
    poem: Option<Vec<String>>,
    /// When a conversation turn last started, or the window came back.
    last_activity: std::time::Instant,
    /// Whether the window is on screen (not hidden to the tray).
    window_visible: bool,
    auto_mode: bool,
    auto_timer: f32,
    input_mode_switchable: bool,
    chat_input: TextBuffer,
    text_input: Option<TextInput>,
    choice: Option<ChoiceMenu>,

    // flow
    in_setup: bool,
    setup_step: u32,
    /// Showing the disclaimer on its own (see [`Config::disclaimer_shown`]).
    in_disclaimer: bool,
    needs_awake: bool,

    commands: Vec<ShellCommand>,
}

/// Streamed lines buffered before the character starts talking: a little more waiting at
/// the start, so the model stays ahead of the reader and the lines then flow unbroken.
const START_AFTER_LINES: usize = 2;

/// She doesn't speak up on her own this soon after anything was said.
const PAUSE_BEFORE_REACHING_OUT: std::time::Duration = std::time::Duration::from_secs(180);
/// Nobody walks in this soon after a turn began: there must be time to read the reply.
const PAUSE_BEFORE_VISIT: std::time::Duration = std::time::Duration::from_secs(45);

/// How long until she speaks up on her own: 20 to 60 minutes, doubled each time she got no
/// answer (up to 8 times as long).
fn reach_out_delay(unanswered: u32) -> std::time::Duration {
    let minutes = (20 + crate::util::random_below(41)) << unanswered.min(3);
    std::time::Duration::from_secs(minutes * 60)
}

/// How long until the next visitor: 30 to 60 minutes, doubled like [`reach_out_delay`].
fn visit_delay(unanswered: u32) -> std::time::Duration {
    let minutes = (30 + crate::util::random_below(31)) << unanswered.min(3);
    std::time::Duration::from_secs(minutes * 60)
}

/// Seconds between lines in auto mode, by speed setting (1-5).
fn auto_delay(speed: i32) -> f32 {
    match speed.clamp(1, 5) {
        1 => 8.0,
        2 => 6.0,
        3 => 3.0,
        4 => 1.5,
        _ => 0.75,
    }
}

impl Controller {
    pub fn new(services: Services, area: Area) -> Self {
        let first_run = !services.config_store.exists();
        let config = services.config_store.load();
        let look = Look::new(config.character);

        let mut controller = Self {
            config,
            services,
            pending_reply: None,
            api_check: None,
            pending_quota: None,
            free_quota: None,
            update_check: None,
            update_check_manual: false,
            update_checked: false,
            presence_start: now_unix(),
            look,
            dialogue: Typewriter::default(),
            stage: Stage::new(area),
            popup: None,
            phase: Phase::Idle,
            menu: Menu::Main,
            script: Vec::new(),
            line_index: 0,
            actions: Vec::new(),
            recovering_from_error: false,
            waiting_for_line: false,
            interrupted_turn: None,
            interrupted_line: false,
            visitor: None,
            reach_out_at: std::time::Instant::now() + reach_out_delay(0),
            unanswered: 0,
            visit_at: std::time::Instant::now() + visit_delay(0),
            draft: String::new(),
            poem: None,
            last_activity: std::time::Instant::now(),
            window_visible: true,
            auto_mode: false,
            auto_timer: 0.0,
            input_mode_switchable: false,
            chat_input: input::new_buffer(),
            text_input: None,
            choice: None,
            in_setup: first_run,
            setup_step: 0,
            in_disclaimer: false,
            needs_awake: true,
            commands: Vec::new(),
        };
        controller.set_character(controller.config.character, false);
        controller.start_music();
        controller
    }

    // ----------------------------------------------------------------------------------
    // Read-only state for the shell
    // ----------------------------------------------------------------------------------

    pub fn look(&self) -> &Look {
        &self.look
    }

    /// The visiting club member, and whether it is them talking.
    pub fn visitor(&self) -> Option<(&Look, bool)> {
        let line = self.script.get(self.line_index);
        let speaks = line.is_some_and(|line| line.speaker.is_some());
        self.visitor.as_ref().map(|look| (look, speaks))
    }

    pub fn dialogue(&self) -> &Typewriter {
        &self.dialogue
    }

    pub fn stage(&self) -> &Stage {
        &self.stage
    }

    pub fn popup(&self) -> Option<&Popup> {
        self.popup.as_ref()
    }

    /// The shell reports where the user dragged the window to.
    pub fn window_moved(&mut self, x: i32, y: i32) {
        self.stage.x = x;
        self.stage.y = y;
    }

    /// The shell reports the usable area of the monitor the window is on.
    pub fn set_area(&mut self, area: Area) {
        self.stage.set_area(area);
    }

    pub fn take_commands(&mut self) -> Vec<ShellCommand> {
        std::mem::take(&mut self.commands)
    }

    /// Whether the controller needs to be ticked continuously (vs. only on events).
    pub fn is_animating(&self) -> bool {
        // A popup holds everything else up, and settings hold up the conversation.
        let paused = matches!(self.menu, Menu::Settings(_));
        self.needs_awake
            || self.popup.is_none()
                && (self.dialogue.is_typing()
                    || !paused && self.phase == Phase::Thinking
                    || !paused && self.auto_mode && self.phase == Phase::Talking)
    }

    // ----------------------------------------------------------------------------------
    // Input from the shell
    // ----------------------------------------------------------------------------------

    /// The user clicked the character (not a button).
    pub fn click(&mut self) {
        if self.popup.is_some() || matches!(self.menu, Menu::Settings(_)) || self.is_checking_api()
        {
            return;
        }
        match self.phase {
            Phase::Idle => self.begin_think(Interaction::Click),
            Phase::Talking if self.dialogue.is_typing() => {
                // click while typing -> skip to the end of the line
                self.auto_mode = false;
                self.dialogue.finish();
            }
            Phase::Talking => self.advance(),
            _ => {}
        }
    }

    /// A number key was pressed (1-based): a keyboard shortcut for the choice buttons.
    pub fn choose(&mut self, number: usize) {
        if let Some(index) = number.checked_sub(1) {
            self.pick_choice(index);
        }
    }

    /// The user picked popup option `index`.
    pub fn answer_popup(&mut self, index: usize) {
        let Some(popup) = self.popup.take() else {
            return;
        };
        let yes = index == 0;
        match popup.kind {
            PopupKind::Message => {}
            PopupKind::ConfirmUpdate => self.confirm_update(yes),
            PopupKind::UpdateFailed => {
                if yes {
                    self.start_update_check(self.update_check_manual);
                }
            }
            PopupKind::JoinDiscord => {
                if yes {
                    self.open_link(services::DISCORD_INVITE);
                }
                self.advance();
            }
            PopupKind::SkipSetup => {
                if yes {
                    self.skip_setup();
                }
            }
            PopupKind::CheckFailed(failed) => self.answer_failed_check(failed, index),
            PopupKind::ConfirmForget => {
                if yes {
                    self.services.memory.clear();
                    self.open_settings(SettingsPage::User);
                }
            }
            PopupKind::ConfirmReset => {
                if yes {
                    self.reset_fully();
                }
            }
            PopupKind::ConfirmPreset(preset) => {
                if yes {
                    self.config.behaviour_preset = preset;
                    self.save_config();
                    self.reset_fully();
                }
            }
        }
    }

    pub fn tick(&mut self, dt: f32) {
        if self.needs_awake {
            self.needs_awake = false;
            self.awake();
        }
        self.poll_update_check();
        self.poll_api_check();
        self.poll_free_quota();
        self.tick_music();

        if self.popup.is_some() {
            return;
        }

        if self.menu != Menu::Main {
            self.dialogue.tick(dt);
            if self.menu != Menu::Setup {
                // conversation is paused while in settings
                return;
            }
        }

        self.poll_reply();
        self.maybe_reach_out();
        match self.phase {
            Phase::Talking if self.auto_mode && !self.dialogue.is_typing() => {
                self.auto_timer += dt;
                if self.auto_timer >= auto_delay(self.config.auto_mode_speed) {
                    self.auto_timer = 0.0;
                    self.advance();
                }
            }
            _ => {}
        }

        self.dialogue.tick(dt);
    }

    // ----------------------------------------------------------------------------------
    // Conversation flow
    // ----------------------------------------------------------------------------------

    /// Runs once at startup and after every reset.
    fn awake(&mut self) {
        if self.in_setup {
            self.show_setup_step();
            return;
        }
        if !self.config.disclaimer_shown {
            self.show_disclaimer();
            return;
        }
        self.show_main_menu();

        // The check runs in the background; its result shows as a popup when it's in.
        if !self.update_checked
            && self.config.check_updates_on_start
            && self.services.updater.is_installed()
        {
            self.update_checked = true;
            self.start_update_check(false);
        }
        self.ask_free_quota();
        self.begin_think(Interaction::WindowOpen);
    }

    fn begin_think(&mut self, interaction: Interaction) {
        self.input_mode_switchable = false;
        self.choice = None;
        self.interrupted_line = self.phase == Phase::Talking;
        self.display_think();
        self.phase = Phase::Thinking;
        // Streamed lines collect here until there are enough to start talking.
        let interrupted = std::mem::take(&mut self.script);
        let visitor = interaction.visitor();
        self.visitor = None;
        if !interaction.unprompted() && self.unanswered > 0 {
            self.unanswered = 0;
            // The user is back: no need to wait out the longer pause.
            self.visit_at = self.visit_at.min(std::time::Instant::now() + visit_delay(0));
        }
        self.reach_out_at = std::time::Instant::now() + reach_out_delay(self.unanswered);
        self.interrupted_turn = Some((interaction.clone(), interrupted));
        self.waiting_for_line = false;

        let character = self.config.character;
        let action = interaction.describe(self.config.display_user_name(), character);
        let current = ChatEntry::user_action(action);

        self.last_activity = std::time::Instant::now();
        let history = self.services.history.entries(character);
        let routes = crate::ai::routes(
            &self.config,
            visitor,
            self.services.memory.facts(character),
            history,
            &current,
        );
        self.services.history.append(character, current);

        // Replacing the handle cancels any request still in flight.
        self.pending_reply = Some(self.services.ai.send(
            routes,
            character,
        ));
    }

    /// Whether the character could start talking right now without cutting anything off.
    fn can_start_turn(&self) -> bool {
        self.popup.is_none()
            && self.menu == Menu::Main
            && self.poem.is_none()
            && !self.is_checking_api()
            && match self.phase {
                Phase::Idle | Phase::AwaitingChoice => true,
                // Not while the user is typing something.
                Phase::AwaitingInput => self.chat_input.view().text.is_empty(),
                // Her last line is still on screen, or she was closed while talking.
                Phase::Talking => {
                    let said = self.line_index + 1 >= self.script.len() && !self.dialogue.is_typing();
                    self.pending_reply.is_none()
                        && !self.recovering_from_error
                        && !self.in_disclaimer
                        && (said || !self.window_visible)
                }
                _ => false,
            }
    }

    /// Whether she may do something on her own, so the app must wake now and then even with
    /// nothing on screen moving.
    pub fn may_speak_up(&self) -> bool {
        !self.config.quiet_mode
    }

    /// Has a visitor now and then, or starts talking after a while without the user saying
    /// anything.
    fn maybe_reach_out(&mut self) {
        let now = std::time::Instant::now();
        let quiet_for = self.last_activity.elapsed();
        let visit = now >= self.visit_at && quiet_for >= PAUSE_BEFORE_VISIT;
        let reach_out = now >= self.reach_out_at && quiet_for >= PAUSE_BEFORE_REACHING_OUT;
        if !(visit || reach_out)
            || !self.may_speak_up()
            || !self.can_start_turn()
            || !user_is_free()
        {
            return;
        }
        self.unanswered += 1;
        let interaction = if visit {
            self.visit_at = now + visit_delay(self.unanswered);
            self.random_visit()
        } else {
            Interaction::ReachOut
        };
        log::info!("Speaking up: {interaction:?}");
        self.begin_think(interaction);
    }

    fn random_visit(&self) -> Interaction {
        let others = Character::ALL.into_iter().filter(|c| *c != self.config.character);
        let others: Vec<Character> = others.collect();
        Interaction::Visit(others[crate::util::random_below(others.len() as u64) as usize])
    }

    /// Brings the window back once she has something to say on her own.
    fn come_back(&mut self) {
        let speaking_up = |(turn, _): &(Interaction, _)| turn.unprompted();
        if !self.window_visible && self.interrupted_turn.as_ref().is_some_and(speaking_up) {
            self.commands.push(ShellCommand::ShowWindow);
        }
    }

    pub fn set_window_visible(&mut self, visible: bool) {
        self.window_visible = visible;
        // Coming back is a fresh start, not a reason to speak at once.
        self.last_activity = std::time::Instant::now();
        // Closed before she could say what she wanted to: then she doesn't come back with it.
        if !visible
            && self.phase == Phase::Thinking
            && let Some((turn, script)) = self.interrupted_turn.take_if(|(turn, _)| turn.unprompted())
        {
            self.pending_reply = None;
            self.turn_failed(turn, script);
        }
    }

    /// Takes in streamed lines and, at the end, the finished reply.
    fn poll_reply(&mut self) {
        let Some(pending) = &self.pending_reply else {
            return;
        };
        let mut lines: Vec<Line> = std::iter::from_fn(|| pending.next_line()).collect();
        let result = pending.poll();
        if result.is_some() {
            // Lines sent just before the result.
            lines.extend(std::iter::from_fn(|| pending.next_line()));
        }

        match self.phase {
            Phase::Thinking => {
                self.script.extend(lines);
                if result.is_none() && self.script.len() >= START_AFTER_LINES {
                    self.come_back();
                    self.dialogue.set_speed(50.0);
                    self.phase = Phase::Talking;
                    self.line_index = 0;
                    self.display_current_line();
                }
            }
            Phase::Talking => {
                self.script.extend(lines);
                self.show_waiting_line();
            }
            _ => {}
        }

        let Some(result) = result else {
            return;
        };
        self.pending_reply = None;
        if self.phase != Phase::Talking {
            self.on_reply(result);
            return;
        }
        // Already talking: the reply only adds what the stream couldn't.
        match result {
            Ok(reply) => {
                if reply.lines.len() > self.script.len() {
                    self.script.extend_from_slice(&reply.lines[self.script.len()..]);
                }
                self.keep(reply.history_entry, &reply.remember, &reply.forget);
                if self.config.character.has_casual_outfit() {
                    self.look.style = reply.style;
                }
                self.actions = reply.actions;
            }
            Err(e) => {
                log::error!("The reply ended badly after it started: {e}");
                self.actions.clear();
            }
        }
        if !self.show_waiting_line() && self.waiting_for_line {
            // Nothing more is coming: finish the script as normal.
            self.waiting_for_line = false;
            self.advance();
        }
    }

    /// Moves on to a line that has just arrived if the user was waiting for it.
    fn show_waiting_line(&mut self) -> bool {
        if self.waiting_for_line && self.line_index + 1 < self.script.len() {
            self.waiting_for_line = false;
            self.line_index += 1;
            self.display_current_line();
            return true;
        }
        false
    }

    fn on_reply(&mut self, result: Result<Reply, AiError>) {
        self.dialogue.set_speed(50.0);
        let reply = match result {
            Ok(reply) => reply,
            Err(e) => {
                log::error!("AI request failed: {e}");
                // A local server that can't be reached is for the user to start.
                let temporary = e.is_temporary()
                    && !(self.config.api == ApiProvider::Custom && matches!(e, AiError::Transport(_)));
                if let Some((turn, script)) = self.interrupted_turn.take() {
                    if turn.unprompted() || temporary {
                        self.turn_failed(turn, script);
                        return;
                    }
                    self.services.history.remove_last(self.config.character);
                    if let Interaction::CustomMessage(text) = turn {
                        self.draft = text;
                    }
                }
                self.handle_error(&e.to_string());
                return;
            }
        };

        if reply.lines.is_empty()
            && let Some((_, script)) = self.interrupted_turn.take_if(|(turn, _)| turn.unprompted())
        {
            // Nothing came to her after all.
            self.services.history.remove_last(self.config.character);
            self.script = script;
            self.resume_last_line();
            return;
        }
        self.keep(reply.history_entry, &reply.remember, &reply.forget);
        self.look.style = if self.config.character.has_casual_outfit() {
            reply.style
        } else {
            Style::Normal
        };
        self.actions = reply.actions;

        if reply.lines.is_empty() {
            self.phase = Phase::Idle;
            self.refresh_display();
        } else {
            self.come_back();
            self.play_script(reply.lines);
        }
    }

    /// Nobody could answer for now: take the turn back and carry on as before. The character
    /// covers for it, unless nobody asked: then it is just tried again later.
    fn turn_failed(&mut self, turn: Interaction, interrupted: Vec<Line>) {
        self.services.history.remove_last(self.config.character);
        if turn.unprompted() {
            // She never said anything, so she wasn't ignored either.
            self.unanswered = self.unanswered.saturating_sub(1);
            let now = std::time::Instant::now();
            self.reach_out_at = now + reach_out_delay(self.unanswered);
            self.visit_at = self.visit_at.min(now + visit_delay(self.unanswered));
            self.script = interrupted;
            self.resume_last_line();
            return;
        }
        if let Interaction::CustomMessage(text) = turn {
            self.draft = text;
        }
        self.play_script(vec![story::offline(self.config.character)]);
    }

    /// Back to the user, with the last line said on screen again.
    fn resume_last_line(&mut self) {
        let last = self.script.last().map_or("", |line| &line.saying);
        self.dialogue.set_speed(50.0);
        self.dialogue.say(last);
        self.dialogue.finish();
        if self.interrupted_line && !self.script.is_empty() {
            // It may not have been read yet.
            self.line_index = self.script.len() - 1;
            self.phase = Phase::Talking;
            return;
        }
        self.end_turn();
        self.input_mode_switchable = self.phase != Phase::Idle;
    }

    /// Stores a reply and what the character learnt from the exchange.
    fn keep(&mut self, entry: ChatEntry, remember: &[String], forget: &[usize]) {
        let character = self.config.character;
        self.services.history.append(character, entry);
        self.services.memory.update(character, remember, forget);
    }

    /// Starts playing `lines` from the first one.
    fn play_script(&mut self, lines: Vec<Line>) {
        self.script = lines;
        self.phase = Phase::Talking;
        self.line_index = 0;
        self.display_current_line();
    }

    /// Something went wrong: Monika explains, then everything resets.
    fn handle_error(&mut self, message: &str) {
        self.stage.place_center_large();
        self.visitor = None;
        self.look = Look::new(Character::Monika);
        self.dialogue.set_speed(50.0);
        self.actions.clear();
        self.recovering_from_error = true;
        let user = self.config.user_name.clone();
        self.play_script(story::error(&user, message));
    }

    fn display_think(&mut self) {
        self.display_think_after("");
    }

    /// Shows `prefix` followed by the "thinking" dots, typed slowly over and over until
    /// something else is said.
    fn display_think_after(&mut self, prefix: &str) {
        self.dialogue.set_speed(2.0);
        self.dialogue.say_looping(prefix, "... ");
    }

    fn display_current_line(&mut self) {
        self.auto_timer = 0.0;
        let Some(line) = self.script.get(self.line_index).cloned() else {
            return;
        };
        self.dialogue.say(&line.saying);
        if line.speaker.is_none()
            && self.pending_reply.is_none()
            && !self.script[self.line_index..].iter().any(|line| line.speaker.is_some())
        {
            self.visitor = None; // She has said her last words and left.
        }
        let look = match line.speaker {
            Some(speaker) => self.visitor.insert(Look::new(speaker)),
            None => &mut self.look,
        };
        look.expression = line.expression;
        look.pose_left = line.pose_left;
        look.pose_right = line.pose_right;

        if self.config.enable_window_controls {
            self.stage.move_to(line.new_x, line.new_scale);
        }
    }

    fn advance(&mut self) {
        // A line that offers the Discord server asks before moving on (once); answering
        // the popup advances.
        if let Some(line) = self.script.get_mut(self.line_index)
            && line.offer_discord
        {
            line.offer_discord = false;
            self.show_popup(
                "Join the DDLC Desktop Discord server for help and news?",
                &["Join", "Not now"],
                PopupKind::JoinDiscord,
            );
            return;
        }

        // The reply is still being written: wait for its next line instead of ending.
        if self.pending_reply.is_some()
            && self.phase == Phase::Talking
            && self.line_index + 1 >= self.script.len()
        {
            self.waiting_for_line = true;
            return;
        }

        self.line_index += 1;
        if self.line_index < self.script.len() {
            self.display_current_line();
            return;
        }

        // end of the script
        self.line_index = 0;
        if self.recovering_from_error {
            self.reset();
        } else if self.in_setup {
            self.setup_step += 1;
            self.show_setup_step();
        } else if self.in_disclaimer {
            self.finish_disclaimer();
        } else {
            self.end_turn();
        }
    }

    /// The character is done talking: over to the user.
    fn end_turn(&mut self) {
        self.visitor = None;
        // The user's answer is next.
        self.services.ai.warm_up(crate::ai::services(&self.config));
        if self.actions.is_empty() {
            self.phase = Phase::Idle;
            self.refresh_display();
        } else {
            match self.config.input_mode {
                InputMode::Text => self.await_input(),
                InputMode::Choice => self.await_choice(false),
            }
            self.input_mode_switchable = true;
        }
    }

    /// Shows the AI's suggested actions as choice buttons. The textbox keeps the last line
    /// said (as in the game); with `show_prompt` it is re-displayed right away.
    fn await_choice(&mut self, show_prompt: bool) {
        let prompt = self
            .script
            .last()
            .map(|line| line.saying.clone())
            .unwrap_or_default();
        self.open_choice(
            ChoicePurpose::AiAction,
            self.actions.clone(),
            prompt,
            show_prompt,
        );
        self.phase = Phase::AwaitingChoice;
    }

    fn await_input(&mut self) {
        self.choice = None;
        self.chat_input.set_text(&std::mem::take(&mut self.draft));
        self.phase = Phase::AwaitingInput;
    }

    /// Re-displays whatever the current phase should show (e.g. after leaving settings).
    fn refresh_display(&mut self) {
        match self.phase {
            Phase::Idle => {
                self.dialogue.set_speed(50.0);
                self.dialogue.say("");
                self.input_mode_switchable = false;
            }
            Phase::Thinking => {
                self.display_think();
                self.input_mode_switchable = false;
            }
            Phase::Talking => {
                self.dialogue.set_speed(50.0);
                self.display_current_line();
                self.input_mode_switchable = false;
            }
            Phase::AwaitingChoice => {
                self.show_choice_prompt();
                self.input_mode_switchable = self.poem.is_none();
            }
            Phase::AwaitingInput => self.input_mode_switchable = true,
            Phase::AwaitingSettingsInput => {}
        }
    }

    fn show_main_menu(&mut self) {
        self.menu = Menu::Main;
        self.refresh_display();
    }

    fn show_popup(&mut self, message: &str, options: &[&str], kind: PopupKind) {
        // About what fits in the box; error messages from servers can be much longer.
        const MAX_CHARS: usize = 180;
        let mut message = message.to_string();
        if let Some((end, _)) = message.char_indices().nth(MAX_CHARS) {
            log::info!("Shortened a message: {message}");
            message.truncate(end);
            message.push('…');
        }
        self.popup = Some(Popup {
            message,
            options: options.iter().map(|s| s.to_string()).collect(),
            kind,
        });
    }

    /// The volume (0–100) to play UI sounds at, or `None` if they are off.
    pub fn ui_sound_volume(&self) -> Option<u32> {
        self.config.ui_sounds.then_some(self.config.sound_volume)
    }

    /// Shows `message` in a popup (for things the shell finds out, like a failed update).
    pub fn notify(&mut self, message: &str) {
        self.show_message(message);
    }

    /// Opens `url` in the browser, or says where to go if that fails.
    pub(super) fn open_link(&mut self, url: &str) {
        if let Err(e) = services::open_url(url) {
            log::warn!("Failed to open browser: {e}");
            self.show_message(&format!(
                "Failed to open web browser. Please visit {url} manually."
            ));
        }
    }

    fn show_message(&mut self, message: &str) {
        self.show_popup(message, &["OK"], PopupKind::Message);
    }

    /// Restarts the conversation (keeps history).
    fn reset(&mut self) {
        self.pending_reply = None; // cancels any in-flight request
        self.waiting_for_line = false;
        self.script.clear();
        self.actions.clear();
        self.line_index = 0;
        // After an error the message that caused it goes back in the text field.
        if !std::mem::take(&mut self.recovering_from_error) {
            self.draft.clear();
        }
        self.text_input = None;
        self.choice = None;
        self.poem = None;
        self.visitor = None;

        self.dialogue.clear();
        self.look = Look::new(self.config.character);
        self.stage.reset();
        self.phase = Phase::Idle;
        self.show_main_menu();

        // greet again on the next tick
        self.needs_awake = true;
    }

    /// Restarts the conversation and forgets the history.
    fn reset_fully(&mut self) {
        self.services.history.clear_channel(self.config.character);
        self.reset();
    }

    fn set_character(&mut self, character: Character, warn_about_preset: bool) {
        self.config.character = character;
        if !character.supports_preset(&self.config.behaviour_preset) {
            if warn_about_preset {
                self.show_message(&format!(
                    "Current behaviour preset '{}' is not supported by the new character. \
                     Reverting to default preset.",
                    self.config.behaviour_preset
                ));
            }
            self.config.behaviour_preset = "default".into();
        }
        self.update_presence(true);
    }

    fn update_presence(&mut self, restart_timer: bool) {
        if restart_timer {
            self.presence_start = now_unix();
        }
        let state = self.config.rpc_enable.then(|| PresenceState {
            status: if self.config.rpc_display_current_character {
                format!("Hanging out with {}!", self.config.character)
            } else {
                "Hanging out with the club!".to_string()
            },
            start_time: self.presence_start,
        });
        self.services.presence.set(state);
    }

    fn save_config(&self) {
        self.services.config_store.save(&self.config);
    }

    /// The "Close" button.
    fn close(&mut self) {
        if self.config.run_in_background {
            self.commands.push(ShellCommand::HideWindow);
            return;
        }
        if !self.in_setup {
            self.save_config();
            let action =
                crate::ai::describe_close(self.config.display_user_name(), self.config.character);
            self.services
                .history
                .append(self.config.character, ChatEntry::user_action(action));
        }
        self.commands.push(ShellCommand::Quit);
    }
}

/// Whether the user is there and not busy with something full screen.
fn user_is_free() -> bool {
    cfg!(test) || crate::platform::user_is_free()
}

fn now_unix() -> i64 {
    chrono::Utc::now().timestamp()
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::history::JsonHistoryRepository;
    use crate::secrets::testing::MemorySecrets;

    /// Fails every request like an image model that is down. Reports each request body.
    fn failing_server() -> (String, std::sync::mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1/responses", listener.local_addr().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let _ = tx.send(String::from_utf8(body).unwrap());
                let body = r#"{"error":{"message":"screening unavailable","code":503}}"#;
                let _ = write!(
                    stream,
                    "HTTP/1.1 503 Down\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        (url, rx)
    }

    fn controller(dir: &std::path::Path, endpoint: String) -> Controller {
        let config_store = ConfigStore::with_secrets(
            dir.join("config.json"),
            Box::new(MemorySecrets::default()),
            Box::new(MemorySecrets::default()),
            Box::new(MemorySecrets::default()),
        );
        config_store.save(&Config {
            api: ApiProvider::Custom,
            custom_endpoint: endpoint,
            disclaimer_shown: true,
            check_updates_on_start: false,
            music_enabled: false,
            rpc_enable: false,
            character: Character::Yuri,
            ..Config::default()
        });
        let waker: Waker = Arc::new(|| {});
        let services = Services {
            config_store,
            history: Box::new(JsonHistoryRepository::open(dir.join("history.json"))),
            memory: MemoryStore::open(dir.join("memories.json")),
            ai: AiClient::new(waker.clone()).unwrap(),
            presence: PresenceService::new(),
            updater: Updater::new(dir.join("updater.exe"), dir.to_path_buf()),
            music: MusicPlayer::new(None, dir),
            waker,
        };
        let mut controller = Controller::new(
            services,
            Area {
                left: 0,
                top: 0,
                width: 1920,
                height: 1040,
            },
        );
        controller.needs_awake = false; // No greeting: the tests start mid-conversation.
        controller.script = vec![Line::new("\"So, that book...\"", "a", "1", "1")];
        controller.actions = vec!["Tell me more".into()];
        controller.phase = Phase::AwaitingInput;
        controller
    }

    fn wait_for_reply(controller: &mut Controller) {
        let start = Instant::now();
        while controller.pending_reply.is_some() {
            assert!(start.elapsed() < Duration::from_secs(30), "no answer");
            std::thread::sleep(Duration::from_millis(10));
            controller.tick(0.01);
        }
    }

    #[test]
    fn a_failure_nobody_asked_for_keeps_the_conversation() {
        let dir = tempfile::tempdir().unwrap();
        let (url, _requests) = failing_server();
        let mut c = controller(dir.path(), url);

        c.begin_think(Interaction::ReachOut);
        assert_eq!(c.phase, Phase::Thinking);
        wait_for_reply(&mut c);
        assert_eq!(c.phase, Phase::AwaitingInput);
        assert_eq!(c.look.character, Character::Yuri, "Monika doesn't take over");
        assert_eq!(c.script.len(), 1);
        assert_eq!(c.actions, ["Tell me more"]);
        assert!(!c.recovering_from_error && !c.needs_awake && c.popup.is_none());

        // An ordinary message that really fails still gets the error story.
        c.begin_think(Interaction::Click);
        wait_for_reply(&mut c);
        assert!(c.recovering_from_error);
    }

    #[test]
    fn a_message_nobody_has_room_for_is_given_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = controller(dir.path(), String::new());
        c.begin_think(Interaction::CustomMessage("Hi there".into()));
        c.pending_reply = None;
        c.on_reply(Err(AiError::Stalled));
        // She covers for it in character, then the message is there to send again.
        assert_eq!((c.phase, c.script.len()), (Phase::Talking, 1));
        assert_eq!(c.look.character, Character::Yuri);
        assert!(c.popup.is_none() && !c.recovering_from_error);
        c.click();
        c.click();
        assert_eq!(c.phase, Phase::AwaitingInput);
        assert_eq!(c.chat_input.text(), "Hi there");
        assert!(c.services.history.entries(Character::Yuri).is_empty());

        // The greeting too: a click tries again.
        c.reset();
        c.needs_awake = false;
        c.begin_think(Interaction::WindowOpen);
        c.pending_reply = None;
        c.on_reply(Err(AiError::Stalled));
        c.click();
        c.click();
        assert_eq!(c.phase, Phase::Idle);
    }

    /// Makes it time for her to speak up.
    fn long_silence(c: &mut Controller) {
        let ago = |seconds| Instant::now().checked_sub(Duration::from_secs(seconds)).unwrap();
        c.last_activity = ago(200);
        c.reach_out_at = ago(1);
    }

    #[test]
    fn speaks_up_on_her_own_unless_quiet() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = controller(dir.path(), String::new());
        c.tick(0.0);
        assert_eq!(c.phase, Phase::AwaitingInput, "not yet");

        long_silence(&mut c);
        c.press(ButtonAction::ToggleQuiet);
        c.tick(0.0);
        assert_eq!(c.phase, Phase::AwaitingInput, "quiet");
        c.press(ButtonAction::ToggleQuiet);
        c.chat_input.set_text("I was about to");
        c.tick(0.0);
        assert_eq!(c.phase, Phase::AwaitingInput, "the user is typing");

        // Her last line may still be on screen, and the window hidden.
        c.chat_input.set_text("");
        c.phase = Phase::Talking;
        c.line_index = 0;
        c.set_window_visible(false);
        long_silence(&mut c);
        c.tick(0.0);
        assert_eq!((c.phase, c.unanswered), (Phase::Thinking, 1));
        assert!(c.reach_out_at > Instant::now() + Duration::from_secs(39 * 60), "less often");
        assert!(c.take_commands().is_empty(), "she has nothing to say yet");
        c.pending_reply = None;
        let json = r#"{"interactions":[{"saying":"Hm."}],"actions":[]}"#;
        c.on_reply(Ok(crate::ai::response::parse_reply(json, Character::Yuri).unwrap()));
        assert_eq!(c.take_commands(), [ShellCommand::ShowWindow]);

        // It fails: nobody notices, and an unread line is still there.
        c.set_window_visible(true);
        c.begin_think(Interaction::ReachOut);
        c.pending_reply = None;
        c.on_reply(Err(AiError::Unparseable));
        assert_eq!((c.phase, c.dialogue.visible()), (Phase::Talking, "Hm."));
        assert!(c.popup.is_none());

        // Closed while she was still thinking of something: she stays away.
        c.begin_think(Interaction::ReachOut);
        c.set_window_visible(false);
        assert!(c.pending_reply.is_none() && c.take_commands().is_empty());
        c.begin_think(Interaction::Click);
        assert_eq!(c.unanswered, 0);
    }

    #[test]
    fn nothing_typed_or_said_is_lost() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = controller(dir.path(), String::new());
        let entries = |c: &Controller| c.services.history.entries(Character::Yuri).len();

        // An error that won't pass: the message is back in the field after the reset.
        c.begin_think(Interaction::CustomMessage("Hello there".into()));
        c.pending_reply = None;
        c.on_reply(Err(AiError::Api("[code 401]".into())));
        assert!(c.recovering_from_error);
        assert_eq!(entries(&c), 0, "the unanswered message is taken back");
        c.reset();
        assert_eq!(c.draft, "Hello there");
        c.reset();
        assert_eq!(c.draft, "", "but not for good");

        // Starting over asks first.
        c.needs_awake = false;
        let hello = ChatEntry::user_action("Hello");
        c.services.history.append(Character::Yuri, hello);
        c.press(ButtonAction::Reset);
        c.answer_popup(1);
        assert_eq!(entries(&c), 1);

        // Setting the app up again keeps the conversations.
        c.in_setup = true;
        c.skip_setup();
        assert_eq!(entries(&c), 1);

        c.press(ButtonAction::Reset);
        c.answer_popup(0);
        assert_eq!(entries(&c), 0);
    }

    #[test]
    fn a_failed_check_does_not_strand_the_conversation() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = controller(dir.path(), String::new());
        c.begin_think(Interaction::Click);
        let target = super::api_check::CheckTarget::Model;
        c.answer_failed_check(FailedCheck { target, value: "x".into(), unknown: false }, 0);
        assert_eq!(c.phase, Phase::AwaitingSettingsInput);
        assert!(matches!(c.menu, Menu::Settings(_)), "the conversation waits meanwhile");
        c.cancel_input();
        assert!(c.phase == Phase::Thinking && c.pending_reply.is_some());
    }

    #[test]
    fn a_failed_visit_is_not_the_users_fault() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = controller(dir.path(), String::new());
        c.unanswered = 1;
        c.visit_at = Instant::now() + Duration::from_secs(120 * 60);
        c.begin_think(Interaction::Visit(Character::Sayori));
        c.pending_reply = None;
        c.on_reply(Err(AiError::Stalled));
        assert_eq!(c.unanswered, 0);
        assert!(c.visit_at <= Instant::now() + Duration::from_secs(60 * 60));
    }

    #[test]
    fn nothing_moves_behind_a_popup() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = controller(dir.path(), String::new());
        c.begin_think(Interaction::Click);
        assert!(c.is_animating());
        c.show_message("Hello");
        assert!(!c.is_animating());
        c.popup = None;
        assert!(c.is_animating());
    }

    #[test]
    fn chatting_does_not_put_visitors_off() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = controller(dir.path(), String::new());
        let ago = |seconds| Instant::now().checked_sub(Duration::from_secs(seconds)).unwrap();
        let is_visit = |c: &Controller| {
            matches!(c.interrupted_turn, Some((Interaction::Visit(_), _)))
        };
        c.visit_at = ago(1);
        c.begin_think(Interaction::Click);
        c.pending_reply = None;
        c.phase = Phase::AwaitingInput;
        c.tick(0.0);
        assert!(!is_visit(&c), "the reply has only just come");

        c.last_activity = ago(60);
        c.tick(0.0);
        assert!(is_visit(&c));
        assert!(c.visit_at > Instant::now() + Duration::from_secs(59 * 60), "less often");
        c.begin_think(Interaction::Click);
        assert!(c.visit_at <= Instant::now() + Duration::from_secs(60 * 60), "the user is back");
    }

    #[test]
    fn a_visitor_comes_and_goes() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = controller(dir.path(), String::new());
        assert_ne!(c.random_visit(), Interaction::Visit(Character::Yuri));
        c.begin_think(Interaction::Visit(Character::Natsuki));
        c.pending_reply = None;
        let json = r#"{"interactions":[
            {"speaker":"Yuri","saying":"Oh?","expression":"nervous","pose":"neutral"},
            {"speaker":"Natsuki","saying":"Hey!","expression":"joyful","pose":"neutral"},
            {"speaker":"Yuri","saying":"H-hello.","expression":"smile","pose":"neutral"},
            {"speaker":"Natsuki","saying":"Bye!","expression":"joyful","pose":"neutral"},
            {"speaker":"Yuri","saying":"She left.","expression":"smile","pose":"neutral"}],
            "actions":["Wave"]}"#;
        c.on_reply(Ok(crate::ai::response::parse_reply(json, Character::Yuri).unwrap()));
        let mut seen = Vec::new();
        while c.phase == Phase::Talking {
            seen.push(c.visitor().map(|(look, speaks)| (look.character, speaks)));
            c.dialogue.finish();
            c.dialogue.tick(0.0);
            c.advance();
        }
        let natsuki = |speaks| Some((Character::Natsuki, speaks));
        assert_eq!(seen, [None, natsuki(true), natsuki(false), natsuki(true), None]);
        assert_eq!(c.look.character, Character::Yuri);
        assert!(c.visitor().is_none() && c.phase == Phase::AwaitingInput);
    }

    #[test]
    fn the_poem_game_sends_the_picked_words() {
        let dir = tempfile::tempdir().unwrap();
        let (url, requests) = failing_server();
        let mut c = controller(dir.path(), url);

        // Stopping goes back to the conversation.
        c.start_poem();
        assert!(!c.can_start_turn(), "nothing interrupts the game");
        c.pick_choice(0);
        c.pick_choice(5);
        assert_eq!((c.phase, c.script.len()), (Phase::AwaitingInput, 1));
        assert!(c.poem.is_none() && c.choice.is_none() && c.can_start_turn());

        c.start_poem();
        let mut picked = Vec::new();
        while let Some(choice) = &c.choice {
            picked.push(choice.options[0].clone());
            c.pick_choice(0);
        }
        assert_eq!(c.phase, Phase::Thinking);
        assert!(requests.recv().unwrap().contains(&picked.join(", ")));
        picked.sort();
        picked.dedup();
        assert_eq!(picked.len(), 8, "no word is offered again");
    }

    #[test]
    fn learns_facts_and_can_have_nothing_to_say() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = controller(dir.path(), String::new());
        let reply = |json: &str| crate::ai::response::parse_reply(json, Character::Yuri).unwrap();

        c.on_reply(Ok(reply(
            r#"{"interactions":[{"saying":"Oh."}],"actions":[],"remember":["Likes tea."]}"#,
        )));
        assert_eq!(c.services.memory.facts(Character::Yuri), ["Likes tea."]);
        c.reset_fully();
        assert_eq!(c.services.memory.facts(Character::Yuri).len(), 1, "a reset keeps them");

        c.needs_awake = false;
        c.script = vec![Line::new("So...", "a", "1", "1")];
        c.actions = vec!["Go on".into()];
        c.begin_think(Interaction::ReachOut);
        c.pending_reply = None;
        c.on_reply(Ok(reply(r#"{"interactions":[],"actions":[]}"#)));
        assert_eq!((c.phase, c.script.len()), (Phase::AwaitingInput, 1));
        assert_eq!(c.actions, ["Go on"]);
    }
}
