//! The application shell: owns the window and wires the event loop to the controller,
//! UI and renderer. Contains no behaviour of its own.

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::ModifiersState;
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
use winit::window::{CursorIcon, Window, WindowId, WindowLevel};

use crate::ai::AiClient;
use crate::config::ConfigStore;
use crate::controller::{ButtonAction, Controller, Services, ShellCommand};
use crate::history::{JsonHistoryRepository, MemoryStore};
use crate::keys::{self, KeyAction, KeyPress};
use crate::paths::AppPaths;
use crate::platform::{self, Area, Geometry, Presenter};
use crate::render::{Frame, PixelRect, Renderer};
use crate::services::music::MusicPlayer;
use crate::services::presence::PresenceService;
use crate::services::sound::{self, Sfx, SoundPlayer};
use crate::services::updater::Updater;
use crate::ui::{self, FrameContext, Hit, HitMap, SpriteResolver};
use crate::util::Waker;

/// Events sent to the event loop from other threads.
#[derive(Debug, Clone, Copy)]
pub enum AppEvent {
    /// A background task has a result; just run a tick.
    Wake,
    ShowWindow,
    Quit,
}

/// Frame interval while something is animating.
const FRAME_INTERVAL: Duration = Duration::from_millis(16);
/// Longest time one tick may advance animations by. A slow frame (such as one that loads
/// new sprites) then slows the typing down for a moment, instead of skipping a chunk of
/// text that was never shown.
const MAX_TICK: f32 = 0.05;
/// Pixels the cursor must move with the button held before a click becomes a drag.
const DRAG_THRESHOLD: f64 = 4.0;
const FALLBACK_DISPLAY: Area = Area {
    left: 0,
    top: 0,
    width: 1920,
    height: 1080,
};
/// Touchpad scrolling that counts as one step of a mouse wheel.
const WHEEL_PIXELS: f64 = 40.0;
/// How often at most to put the window back to its size after something else changed it.
const RESIZE_FIX_INTERVAL: Duration = Duration::from_millis(250);
/// How often to check for the end of a music track while nothing else is happening.
const MUSIC_POLL: Duration = Duration::from_millis(500);
/// How often to check whether she wants to say something on her own; that's minutes apart.
const SPEAK_UP_POLL: Duration = Duration::from_secs(5);

/// Runs the app. `notice` is shown in a popup once the window is up. `wait_for_show`
/// returns each time another copy was started and wants this one to show itself.
pub fn run(
    paths: AppPaths,
    notice: Option<&'static str>,
    wait_for_show: Box<dyn Fn() + Send>,
) -> Result<()> {
    paths.verify_assets()?;
    // While an unfinished update is still there, manifest.json is the updater's to fix.
    if !crate::services::updater::update_interrupted(paths.root()) {
        write_manifest(&paths);
    }

    let event_loop = EventLoop::<AppEvent>::with_user_event()
        .build()
        .context("failed to create the event loop")?;
    let proxy = event_loop.create_proxy();
    std::thread::spawn(move || {
        loop {
            wait_for_show();
            if proxy.send_event(AppEvent::ShowWindow).is_err() {
                return;
            }
        }
    });
    let mut app = App {
        paths,
        notice,
        proxy: event_loop.create_proxy(),
        running: None,
        error: None,
    };
    event_loop.run_app(&mut app)?;

    match app.error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// `manifest.json` tells the updater which version is installed.
fn write_manifest(paths: &AppPaths) {
    let manifest = serde_json::json!({ "version": crate::VERSION });
    if let Err(e) = crate::util::write_json_atomic(&paths.manifest_file(), &manifest) {
        log::warn!("Failed to write manifest.json: {e}");
    }
}

struct App {
    paths: AppPaths,
    notice: Option<&'static str>,
    proxy: EventLoopProxy<AppEvent>,
    running: Option<Running>,
    error: Option<anyhow::Error>,
}

/// Mouse state used to distinguish clicks from drags.
#[derive(Default)]
struct Pointer {
    position: Option<PhysicalPosition<f64>>,
    pressed_at: Option<PhysicalPosition<f64>>,
}

struct Running {
    window: Arc<Window>,
    presenter: Box<dyn Presenter>,
    renderer: Renderer,
    /// Keeps the audio device open (sounds and music stop when it is dropped).
    _audio: Option<rodio::MixerDeviceSink>,
    sounds: SoundPlayer,
    /// The clickable thing under the pointer, to play the hover sound once per entry.
    hovered: Option<Hit>,
    sprites: SpriteResolver,
    controller: Controller,
    _tray: Option<tray_icon::TrayIcon>,

    pointer: Pointer,
    modifiers: ModifiersState,
    /// Scrolling of the textbox buttons, and wheel movement short of one more button.
    first_button: usize,
    wheel: f64,
    /// Whether the input method is enabled (only while a text field has the keyboard).
    ime_allowed: bool,
    ime_area: Option<PixelRect>,
    hits: HitMap,
    last_frame: Option<Frame>,
    applied_geometry: Option<Geometry>,
    /// Something else changed the window's size, and when that was last put right.
    wrong_size: bool,
    last_resize_fix: Option<Instant>,
    visible: bool,
    last_tick: Instant,
    /// Whether the loop has been sleeping until the next event (nothing animating). That
    /// wait isn't animation time: counting it made text start several characters in.
    idle: bool,
}

impl ApplicationHandler<AppEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.running.is_some() {
            return;
        }
        match Running::start(&self.paths, self.proxy.clone(), event_loop) {
            Ok(mut running) => {
                if let Some(notice) = self.notice.take() {
                    running.controller.notify(notice);
                }
                self.running = Some(running);
            }
            Err(e) => {
                self.error = Some(e);
                event_loop.exit();
            }
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: AppEvent) {
        let Some(app) = &mut self.running else { return };
        match event {
            AppEvent::Wake => {}
            AppEvent::ShowWindow => {
                app.presenter.show(true);
                app.visible = true;
                app.controller.set_window_visible(true);
                app.last_frame = None;
            }
            AppEvent::Quit => event_loop.exit(),
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(app) = &mut self.running else { return };
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::CursorMoved { position, .. } => {
                app.pointer.position = Some(position);
                app.update_hover();
                if let Some(start) = app.pointer.pressed_at {
                    let (dx, dy) = (position.x - start.x, position.y - start.y);
                    if dx.abs() >= DRAG_THRESHOLD || dy.abs() >= DRAG_THRESHOLD {
                        app.pointer.pressed_at = None;
                        if let Err(e) = app.window.drag_window() {
                            log::warn!("Failed to start window drag: {e}");
                        }
                    }
                }
            }
            WindowEvent::CursorLeft { .. } => {
                app.pointer.position = None;
                app.hovered = None;
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => match state {
                ElementState::Pressed => app.pointer.pressed_at = app.pointer.position,
                ElementState::Released => {
                    // a release without a drag is a click
                    if app.pointer.pressed_at.take().is_some() {
                        app.click();
                    }
                }
            },
            WindowEvent::MouseWheel { delta, .. } => {
                let notches = match delta {
                    // Down and right both go forward.
                    MouseScrollDelta::LineDelta(x, y) => f64::from(x - y),
                    MouseScrollDelta::PixelDelta(p) => (p.x - p.y) / WHEEL_PIXELS,
                };
                app.wheel += notches;
                app.scroll_buttons(app.wheel.trunc() as isize);
                app.wheel = app.wheel.fract();
            }
            // A minimised window is parked far off the screen.
            WindowEvent::Moved(position) if position.x > -32000 => {
                app.controller.window_moved(position.x, position.y);
                // Only the position is known to be applied: keep whatever size was.
                app.applied_geometry = app.applied_geometry.map(|g| Geometry {
                    x: position.x,
                    y: position.y,
                    ..g
                });
            }
            WindowEvent::ModifiersChanged(modifiers) => app.modifiers = modifiers.state(),
            WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() => {
                let base = event.key_without_modifiers();
                let press = KeyPress {
                    logical: &event.logical_key,
                    base: &base,
                    text: event.text.as_deref(),
                    modifiers: app.modifiers,
                };
                for action in keys::actions(&press) {
                    app.key_action(action);
                }
            }
            WindowEvent::Ime(ime) => match ime {
                Ime::Preedit(text, cursor) => app
                    .controller
                    .set_composition(&text, cursor.map(|(start, _)| start)),
                Ime::Commit(text) => {
                    app.controller.set_composition("", None);
                    app.key_action(KeyAction::Edit(crate::text_edit::EditCommand::Insert(text)));
                }
                Ime::Disabled => app.controller.set_composition("", None),
                Ime::Enabled => {}
            },
            WindowEvent::ScaleFactorChanged {
                mut inner_size_writer,
                ..
            } => {
                // Keep our own pixel size when moving between monitors.
                let size = app.controller.stage().size;
                let _ = inner_size_writer.request_inner_size(PhysicalSize::new(size, size));
                app.last_frame = None;
            }
            WindowEvent::RedrawRequested => app.last_frame = None,
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(app) = &mut self.running else { return };
        app.update(event_loop);
        app.idle = !app.controller.is_animating();
        if app.idle && app.visible && app.wrong_size {
            event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + RESIZE_FIX_INTERVAL));
        } else if app.idle && app.controller.is_music_playing() {
            // Wake now and then to start the next track when this one ends.
            event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + MUSIC_POLL));
        } else if app.idle && app.controller.may_speak_up() {
            event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + SPEAK_UP_POLL));
        } else if app.idle {
            event_loop.set_control_flow(ControlFlow::Wait);
        } else {
            event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + FRAME_INTERVAL));
        }
    }
}

impl Running {
    fn start(
        paths: &AppPaths,
        proxy: EventLoopProxy<AppEvent>,
        event_loop: &ActiveEventLoop,
    ) -> Result<Self> {
        let display = platform::work_area(None)
            .or_else(|| {
                let size = event_loop.primary_monitor()?.size();
                Some(Area {
                    left: 0,
                    top: 0,
                    width: size.width as i32,
                    height: size.height as i32,
                })
            })
            .unwrap_or(FALLBACK_DISPLAY);

        let sprites = SpriteResolver::new(paths.images(), paths.gui());
        for required in [sprites.textbox(), sprites.popup_frame()] {
            anyhow::ensure!(
                required.is_file(),
                "Failed to load GUI sprite from {}",
                required.display()
            );
        }

        let waker: Waker = {
            let proxy = std::sync::Mutex::new(proxy.clone());
            Arc::new(move || {
                if let Ok(proxy) = proxy.lock() {
                    let _ = proxy.send_event(AppEvent::Wake);
                }
            })
        };

        // Reading every installed font takes a while: do it alongside the rest.
        let fonts = paths.fonts();
        let renderer = std::thread::spawn(move || Renderer::new(&fonts));

        std::fs::create_dir_all(paths.data_dir())?;
        let audio = sound::open_output();
        let mixer = audio.as_ref().map(|a| a.mixer().clone());
        let services = Services {
            config_store: ConfigStore::new(paths.config_file()),
            history: Box::new(JsonHistoryRepository::open(paths.history_file())),
            memory: MemoryStore::open(paths.memory_file()),
            ai: AiClient::new(waker.clone())?,
            presence: PresenceService::new(),
            updater: Updater::new(paths.updater_exe(), paths.root().to_path_buf()),
            music: MusicPlayer::new(mixer.clone(), &paths.music()),
            waker,
        };
        let controller = Controller::new(services, display);

        let window = Arc::new(event_loop.create_window(window_attributes(&controller))?);
        window.set_cursor(CursorIcon::Pointer);
        let presenter = platform::create_presenter(window.clone())?;

        let tray = match crate::tray::create(proxy) {
            Ok(tray) => Some(tray),
            Err(e) => {
                log::warn!("Failed to create tray icon: {e}");
                None
            }
        };

        let mut running = Self {
            window,
            presenter,
            renderer: renderer.join().map_err(|_| anyhow::anyhow!("Failed to load the fonts"))?,
            sounds: SoundPlayer::new(mixer, &paths.ui_sounds()),
            _audio: audio,
            hovered: None,
            sprites,
            controller,
            _tray: tray,
            pointer: Pointer::default(),
            modifiers: ModifiersState::empty(),
            first_button: 0,
            wheel: 0.0,
            ime_allowed: false,
            ime_area: None,
            hits: HitMap::default(),
            last_frame: None,
            applied_geometry: None,
            wrong_size: false,
            last_resize_fix: None,
            visible: true,
            last_tick: Instant::now(),
            idle: false,
        };
        running.redraw();
        running.presenter.show(false);
        Ok(running)
    }

    fn update(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let dt = if self.idle {
            0.0
        } else {
            (now - self.last_tick).as_secs_f32().min(MAX_TICK)
        };
        self.last_tick = now;

        self.controller.tick(dt);
        for command in self.controller.take_commands() {
            match command {
                ShellCommand::Quit => event_loop.exit(),
                ShellCommand::HideWindow => {
                    self.presenter.hide();
                    self.visible = false;
                    self.controller.set_window_visible(false);
                }
                ShellCommand::ShowWindow => {
                    self.presenter.show(false);
                    self.visible = true;
                    self.controller.set_window_visible(true);
                    self.last_frame = None;
                }
            }
        }
        if self.visible {
            if let Some(area) = platform::work_area(Some(&self.window)) {
                self.controller.set_area(area);
            }
            self.check_window_size();
            self.redraw();
        }
        self.sync_ime();
    }

    fn key_action(&mut self, action: KeyAction) {
        let c = &mut self.controller;
        match action {
            KeyAction::Edit(command) => c.edit(command),
            KeyAction::Submit => c.submit_input(),
            KeyAction::Cancel => c.cancel_input(),
            KeyAction::Copy => c.copy_input(false),
            KeyAction::Cut => c.cut_input(),
            KeyAction::Paste => c.paste_input(),
            KeyAction::Choose(number) => c.choose(number),
        }
    }

    /// Enables the input method only while typing, and keeps its candidate window next
    /// to the caret.
    fn sync_ime(&mut self) {
        let editing = self.visible && self.controller.is_editing();
        if editing != self.ime_allowed {
            self.window.set_ime_allowed(editing);
            self.ime_allowed = editing;
            self.ime_area = None;
        }
        if !editing {
            return;
        }
        let caret = self.renderer.caret();
        if let Some(c) = caret
            && caret != self.ime_area
        {
            self.ime_area = caret;
            self.window.set_ime_cursor_area(
                PhysicalPosition::new(c.x as f64, c.y as f64),
                PhysicalSize::new(c.w.max(1.0) as u32, c.h.max(1.0) as u32),
            );
        }
    }

    fn cursor_normalized(&self) -> Option<(f32, f32)> {
        let size = self.controller.stage().size.max(1) as f64;
        self.pointer
            .position
            .map(|p| ((p.x / size) as f32, (p.y / size) as f32))
    }

    /// What can be clicked under the pointer (a disabled button can't).
    fn clickable_under_pointer(&self) -> Option<Hit> {
        let hit = self.cursor_normalized().and_then(|p| self.hits.hit(p))?;
        match hit {
            Hit::Button { enabled: false, .. } => None,
            hit => Some(hit),
        }
    }

    /// Plays the hover sound when the pointer moves onto something clickable.
    fn update_hover(&mut self) {
        let hovered = self.clickable_under_pointer();
        if hovered.is_some() && hovered != self.hovered {
            self.play(Sfx::Hover);
        }
        self.hovered = hovered;
    }

    fn play(&self, sfx: Sfx) {
        if let Some(volume) = self.controller.ui_sound_volume() {
            self.sounds.play(sfx, volume);
        }
    }

    fn click(&mut self) {
        let hit = self.cursor_normalized().and_then(|p| self.hits.hit(p));
        match hit {
            Some(Hit::Button { action, enabled }) => {
                if enabled {
                    self.controller.press(action);
                    if matches!(action, ButtonAction::Open(_) | ButtonAction::BackToMain) {
                        self.first_button = 0; // Another row.
                    }
                }
            }
            Some(Hit::Choice(index)) => self.controller.pick_choice(index),
            Some(Hit::PopupOption(index)) => self.controller.answer_popup(index),
            Some(Hit::ScrollButtons(step)) => self.scroll_buttons(step),
            None => self.controller.click(),
        }
        // After the action, so a volume change is heard at the new volume.
        if matches!(
            hit,
            Some(Hit::Button { enabled: true, .. } | Hit::Choice(_) | Hit::PopupOption(_))
        ) {
            self.play(Sfx::Select);
        }
    }

    /// The end of the row is only known when it is laid out, which corrects this.
    fn scroll_buttons(&mut self, step: isize) {
        self.first_button = self.first_button.saturating_add_signed(step);
    }

    /// Something other than us may have resized the window (Windows DPI handling when it
    /// changes monitor or scale, for one). The frame is drawn for the stage's size, so a
    /// window of any other size cuts the character off: present again at the stage's size.
    fn check_window_size(&mut self) {
        let size = self.window.inner_size();
        let wanted = self.controller.stage().size;
        // Until the stage's size has been presented there is nothing to compare. Zero while
        // minimised; nothing to fix there.
        let presented = self.applied_geometry.is_some_and(|g| g.size == wanted);
        self.wrong_size = presented
            && size.width != 0
            && size.height != 0
            && (size.width, size.height) != (wanted, wanted);
        let recent = |at: Instant| at.elapsed() < RESIZE_FIX_INTERVAL;
        if self.wrong_size && !self.last_resize_fix.is_some_and(recent) {
            log::info!(
                "Window was resized to {}x{}, expected {wanted}x{wanted}; resizing it back",
                size.width,
                size.height
            );
            self.last_resize_fix = Some(Instant::now());
            self.applied_geometry = None;
        }
    }

    /// Builds the frame and presents it if anything changed.
    fn redraw(&mut self) {
        let cursor = self.cursor_normalized();
        let (frame, hits) = ui::build_frame(
            &self.controller,
            FrameContext {
                text: self.renderer.text(),
                sprites: &mut self.sprites,
                cursor,
                first_button: &mut self.first_button,
            },
        );
        self.hits = hits;

        let stage = self.controller.stage();
        let geometry = Geometry {
            x: stage.x,
            y: stage.y,
            size: stage.size,
        };
        let move_window = self.applied_geometry != Some(geometry);
        if !move_window && self.last_frame.as_ref() == Some(&frame) {
            return;
        }

        let pixels = self.renderer.render(&frame);
        // Otherwise try again at the next frame.
        if self
            .presenter
            .present(pixels, move_window.then_some(geometry))
        {
            self.applied_geometry = Some(geometry);
            self.last_frame = Some(frame);
        } else {
            self.wrong_size = true; // Keeps the loop awake for that.
        }
    }
}

fn window_attributes(controller: &Controller) -> winit::window::WindowAttributes {
    let stage = controller.stage();
    let attributes = Window::default_attributes()
        .with_title("DDLC Desktop")
        .with_decorations(false)
        .with_resizable(false)
        .with_visible(false)
        .with_active(false)
        .with_window_level(WindowLevel::AlwaysOnTop)
        .with_inner_size(PhysicalSize::new(stage.size, stage.size))
        .with_position(PhysicalPosition::new(stage.x, stage.y));

    #[cfg(windows)]
    let attributes = {
        use winit::platform::windows::WindowAttributesExtWindows;
        attributes
            .with_skip_taskbar(true)
            .with_undecorated_shadow(false)
    };
    #[cfg(not(windows))]
    let attributes = attributes.with_transparent(true);

    attributes
}
