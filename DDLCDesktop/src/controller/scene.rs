//! Presentation state owned by the controller: what the character looks like, what text
//! is being "typed" into the textbox, and where the window is. Pure data, no rendering.

use crate::platform::Area;
use crate::ai::response::Style;
use crate::character::Character;
use crate::character::profile::{DEFAULT_EXPRESSION, DEFAULT_POSE};

/// The "typewriter" effect for dialogue text.
#[derive(Debug, Clone)]
pub struct Typewriter {
    target: String,
    /// Number of `char`s currently revealed.
    shown: usize,
    total: usize,
    timer: f32,
    chars_per_second: f32,
    typing: bool,
    /// For looping text (the "thinking" dots): how many `char`s stay shown when it
    /// starts over. `None` for normal text, which stops once fully typed.
    loop_from: Option<usize>,
}

impl Default for Typewriter {
    fn default() -> Self {
        Self {
            target: String::new(),
            shown: 0,
            total: 0,
            timer: 0.0,
            chars_per_second: 50.0,
            typing: false,
            loop_from: None,
        }
    }
}

impl Typewriter {
    pub fn set_speed(&mut self, chars_per_second: f32) {
        self.chars_per_second = chars_per_second.max(0.1);
    }

    /// Starts typing `text` from the beginning.
    pub fn say(&mut self, text: &str) {
        self.target = text.to_string();
        self.total = self.target.chars().count();
        self.shown = 0;
        self.timer = 0.0;
        self.typing = true;
        self.loop_from = None;
    }

    /// Shows `prefix` at once, types `text` after it, and keeps typing `text` again from
    /// the start of it until something else is said. Used for "thinking" indicators like
    /// `"... "` or `"Checking for updates... "`.
    pub fn say_looping(&mut self, prefix: &str, text: &str) {
        self.say(&format!("{prefix}{text}"));
        let start = prefix.chars().count();
        self.shown = start;
        self.loop_from = Some(start);
    }

    /// Shows `text` fully, without the typing effect.
    pub fn say_immediately(&mut self, text: &str) {
        if self.target != text {
            self.target = text.to_string();
            self.total = self.target.chars().count();
        }
        self.shown = self.total;
        self.timer = 0.0;
        self.typing = false;
        self.loop_from = None;
    }

    /// Skips to the end of the current text (looping text starts over on the next tick).
    pub fn finish(&mut self) {
        self.shown = self.total;
        self.timer = 0.0;
        self.typing = false;
    }

    pub fn clear(&mut self) {
        self.say_immediately("");
    }

    pub fn tick(&mut self, dt: f32) {
        if self.shown < self.total {
            self.timer += dt;
            let per_char = 1.0 / self.chars_per_second;
            while self.timer >= per_char && self.shown < self.total {
                self.timer -= per_char;
                self.shown += 1;
            }
        } else if let Some(start) = self.loop_from {
            self.shown = start;
            self.timer = 0.0;
            self.typing = true;
        } else {
            self.typing = false;
        }
    }

    pub fn is_typing(&self) -> bool {
        self.typing
    }

    /// Whether there is any text at all (even if none is revealed yet).
    pub fn has_text(&self) -> bool {
        !self.target.is_empty()
    }

    /// The currently revealed part of the text.
    pub fn visible(&self) -> &str {
        match self.target.char_indices().nth(self.shown) {
            Some((byte, _)) => &self.target[..byte],
            None => &self.target,
        }
    }
}

/// Which sprites make up the character right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Look {
    pub character: Character,
    pub expression: String,
    pub pose_left: String,
    pub pose_right: String,
    pub style: Style,
}

impl Look {
    pub fn new(character: Character) -> Self {
        Self {
            character,
            expression: DEFAULT_EXPRESSION.into(),
            pose_left: DEFAULT_POSE.into(),
            pose_right: DEFAULT_POSE.into(),
            style: Style::Normal,
        }
    }
}

/// Window geometry in physical pixels. The window is always square.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stage {
    pub x: i32,
    pub y: i32,
    pub size: u32,
    /// The usable area of the monitor she is on.
    pub area: Area,
    /// Width of the main display, which text outlines are scaled to.
    pub display_width: i32,
}

pub const DEFAULT_SIZE: u32 = 600;
const DEFAULT_RIGHT_MARGIN: i32 = 100;

impl Stage {
    pub fn new(area: Area) -> Self {
        let mut stage = Self {
            x: 0,
            y: 0,
            size: DEFAULT_SIZE,
            area,
            display_width: area.width,
        };
        stage.reset();
        stage
    }

    /// The largest size that isn't cut off at any side.
    fn max_size(&self) -> i32 {
        self.area.width.min(self.area.height).max(1)
    }

    /// Default size, bottom-right of the screen.
    pub fn reset(&mut self) {
        let center = self.area.left + self.area.width
            - DEFAULT_SIZE as i32 / 2
            - DEFAULT_RIGHT_MARGIN;
        self.place_bottom(center, DEFAULT_SIZE);
    }

    /// Given size, horizontally centred at `center_x`, standing on the bottom of the screen
    /// (on the taskbar, which would cover her buttons).
    pub fn place_bottom(&mut self, center_x: i32, size: u32) {
        let size = (size as i32).min(self.max_size());
        self.size = size as u32;
        self.stand_at(center_x - size / 2);
    }

    /// Stands on the bottom of the screen at `x`, fully inside it.
    fn stand_at(&mut self, x: i32) {
        let (area, size) = (self.area, self.size as i32);
        self.x = x.min(area.left + area.width - size).max(area.left);
        self.y = area.top + area.height - size;
    }

    /// Large and centred, used for scripted scenes.
    pub fn place_center_large(&mut self) {
        self.place_bottom(self.area.left + self.area.width / 2, 1000);
    }

    /// Lets the AI move her to `x` (0-100, left to right) and resize her (1-10). With
    /// neither she stays exactly where she is, which may be where the user put her.
    pub fn move_to(&mut self, x: Option<i32>, scale: Option<i32>) {
        if x.is_none() && scale.is_none() {
            return;
        }
        if let Some(scale) = scale {
            let max = (self.area.height as f32 * 0.95).min(self.max_size() as f32);
            let min = (self.area.height as f32 * 0.5).min(max);
            let t = (scale.clamp(1, 10) - 1) as f32 / 9.0;
            self.size = (min + t * (max - min)).max(1.0) as u32;
        }
        let x = x.map_or(self.x, |percent| {
            self.area.left + (percent.clamp(0, 100) as f32 / 100.0 * self.area.width as f32) as i32
        });
        self.stand_at(x);
    }

    /// The monitor she is on changed: another one, or its resolution or taskbar. Brings her
    /// back if she no longer fits or ended up off the screen.
    pub fn set_area(&mut self, area: Area) {
        if self.area == area {
            return;
        }
        let standing = self.y + self.size as i32 == self.area.top + self.area.height;
        self.area = area;
        self.size = self.size.min(self.max_size() as u32);
        const VISIBLE: i32 = 40;
        let size = self.size as i32;
        let off_screen = self.x + size < area.left + VISIBLE
            || self.x > area.left + area.width - VISIBLE
            || self.y + size < area.top + VISIBLE
            || self.y > area.top + area.height - VISIBLE;
        if off_screen || standing {
            self.stand_at(self.x);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typewriter_reveals_over_time() {
        let mut t = Typewriter::default();
        t.set_speed(10.0);
        t.say("héllo");
        assert!(t.is_typing());
        assert_eq!(t.visible(), "");
        t.tick(0.25);
        assert_eq!(t.visible(), "hé");
        t.tick(1.0);
        assert_eq!(t.visible(), "héllo");
        t.tick(0.0);
        assert!(!t.is_typing());
    }

    #[test]
    fn looping_text_starts_over_after_prefix() {
        let mut t = Typewriter::default();
        t.set_speed(2.0);
        t.say_looping("Checking for updates", "..");
        assert_eq!(t.visible(), "Checking for updates");
        t.tick(0.5);
        assert_eq!(t.visible(), "Checking for updates.");
        t.tick(0.5);
        assert_eq!(t.visible(), "Checking for updates..");
        // Fully typed: the next tick starts the dots again.
        t.tick(0.0);
        assert_eq!(t.visible(), "Checking for updates");
        assert!(t.is_typing());
        t.tick(0.5);
        assert_eq!(t.visible(), "Checking for updates.");

        // Saying anything else stops the loop.
        t.say_immediately("Hi");
        t.tick(1.0);
        assert_eq!(t.visible(), "Hi");
        assert!(!t.is_typing());
    }

    #[test]
    fn stage_defaults_bottom_right() {
        let s = Stage::new(MAIN);
        // On top of the taskbar.
        assert_eq!((s.x, s.y, s.size), (1220, 440, 600));
    }

    const MAIN: Area = Area {
        left: 0,
        top: 0,
        width: 1920,
        height: 1040,
    };

    /// Whether the whole window is inside the monitor's area.
    fn fits(s: &Stage) -> bool {
        let (a, size) = (s.area, s.size as i32);
        s.x >= a.left
            && s.x + size <= a.left + a.width
            && s.y >= a.top
            && s.y + size <= a.top + a.height
    }

    #[test]
    fn she_is_never_cut_off() {
        let portrait = Area {
            left: 3440,
            top: -266,
            width: 1200,
            height: 1872,
        };
        for area in [MAIN, portrait] {
            let mut s = Stage::new(area);
            assert!(fits(&s));
            for x in [0, 50, 100] {
                for scale in [None, Some(1), Some(10)] {
                    s.move_to(Some(x), scale);
                    assert!(fits(&s), "{s:?}");
                }
            }
            s.place_center_large();
            assert!(fits(&s));
        }
    }

    #[test]
    fn she_stays_where_the_user_put_her() {
        let mut s = Stage::new(MAIN);
        (s.x, s.y) = (300, 100);
        s.move_to(None, None);
        assert_eq!((s.x, s.y), (300, 100));

        // Her monitor is unplugged: back onto the one that is left.
        (s.x, s.y) = (4000, 200);
        s.set_area(Area { width: 1600, ..MAIN });
        assert!(fits(&s));
    }
}
