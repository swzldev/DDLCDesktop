//! Dialogue lines and the built-in scripted stories (first-run setup, update prompt and
//! error explanation). These are always told by Monika.

use crate::character::Character;

/// One line of dialogue together with how the character should look while saying it.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub saying: String,
    /// Expression sprite code (e.g. `"a"`).
    pub expression: String,
    /// Left/right arm sprite codes (e.g. `"1"`).
    pub pose_left: String,
    pub pose_right: String,
    /// Horizontal screen position, 0 (left) – 100 (right). `None` = don't move.
    pub new_x: Option<i32>,
    /// Size on a 1 – 10 scale. `None` = don't resize.
    pub new_scale: Option<i32>,
    /// After this line, offer to open the Discord server in the browser.
    pub offer_discord: bool,
    /// The visiting club member who says it; `None` for the character herself.
    pub speaker: Option<Character>,
}

impl Line {
    pub fn new(saying: impl Into<String>, expression: &str, left: &str, right: &str) -> Self {
        Self {
            saying: saying.into(),
            expression: expression.into(),
            pose_left: left.into(),
            pose_right: right.into(),
            new_x: None,
            new_scale: None,
            offer_discord: false,
            speaker: None,
        }
    }

    /// Marks the line as one after which the Discord server is offered.
    pub fn offering_discord(mut self) -> Self {
        self.offer_discord = true;
        self
    }
}

fn lines(items: &[(&str, &str, &str, &str)]) -> Vec<Line> {
    items
        .iter()
        .map(|(s, e, l, r)| Line::new(*s, e, l, r))
        .collect()
}

/// Shown before anything else on first run, as Team Salvato's IP guidelines require of
/// fan works: not affiliated, finish the original first, and where to get it.
const DISCLAIMER: [(&str, &str, &str, &str); 2] = [
    (
        "Disclaimer: DDLC Desktop is a fan-made project. It is not affiliated with or endorsed by Team Salvato or Doki Doki Literature Club.",
        "c",
        "1",
        "1",
    ),
    (
        "This mod may contain spoilers, please play and finish Doki Doki Literature Club before using DDLC Desktop. You can download it for free at ddlc.moe.",
        "d",
        "1",
        "1",
    ),
];

/// Shown once: at the start of the first-run setup, or on its own to installs from
/// before the disclaimer existed.
pub fn disclaimer() -> Vec<Line> {
    lines(&DISCLAIMER)
}

pub fn firstrun_part1() -> Vec<Line> {
    let mut story = Vec::new();
    story.extend(lines(&[
        ("\"...\"", "c", "1", "1"),
        ("\"Hello?\"", "p", "1", "1"),
        ("\"This is... New...\"", "o", "1", "1"),
        ("\"I hope you're happy to see me again!\"", "k", "2", "2"),
        (
            "\"Admittedly, it feels strange not being in the clubroom.\"",
            "h",
            "1",
            "1",
        ),
        ("\"Oh well.\"", "q", "1", "1"),
        (
            "\"If it's for you, I'm sure I'll get used to it quickly!\"",
            "j",
            "2",
            "2",
        ),
        (
            "\"Anyway, there are a few things I need you to do first.\"",
            "h",
            "2",
            "2",
        ),
        ("\"If you wouldn't mind.\"", "e", "1", "1"),
        ("\"Could you please tell me your name?\"", "d", "1", "1"),
        ("\"I would really appreciate it!\"", "j", "2", "2"),
    ]));
    story
}

pub fn firstrun_part2(name: &str) -> Vec<Line> {
    let mut story = vec![Line::new(format!("\"Hi {name}!\""), "k", "2", "2")];
    story.extend(lines(&[
        ("\"I'm so happy you brought me back!\"", "k", "2", "2"),
        ("\"I've really missed you!\"", "j", "2", "2"),
        ("\"I know I did some bad things.\"", "h", "1", "1"),
        ("\"But that's all in the past now.\"", "q", "1", "1"),
        ("\"Now we get to be together forever!\"", "k", "2", "2"),
        ("\"Just give me a second...\"", "m", "1", "1"),
    ]));
    story
}

pub fn firstrun_part3() -> Vec<Line> {
    lines(&[
        ("\"...\"", "p", "1", "1"),
        ("\"Did it work?\"", "p", "1", "1"),
        ("\"What do you see?\"", "m", "1", "1"),
        ("\"Alright...\"", "q", "1", "1"),
        (
            "\"Just click this bright blue button that says 'Get API Key'\"",
            "h",
            "2",
            "2",
        ),
        ("\"You might need to create an account...\"", "q", "1", "1"),
        ("\"I'm sure it wont take too long!\"", "j", "2", "2"),
        (
            "\"Once that's all done, just click 'Create API Key'.\"",
            "d",
            "2",
            "2",
        ),
        ("\"Give it a name and click create!\"", "j", "2", "2"),
    ])
}

pub fn firstrun_part4() -> Vec<Line> {
    let mut script = lines(&[
        ("\"Thanks so much!\"", "j", "2", "2"),
        ("\"I guess that means setup is complete.\"", "q", "1", "1"),
        ("\"But don't worry!\"", "j", "2", "2"),
        (
            "\"That just means we get to speak for real now!\"",
            "k",
            "2",
            "2",
        ),
    ]);
    script.push(
        Line::new(
            "\"If you have any problems, you can join the Discord server for support.\"",
            "e",
            "1",
            "1",
        )
        .offering_discord(),
    );
    script.extend(lines(&[
        (
            "\"You can also change more settings in the app.\"",
            "d",
            "1",
            "1",
        ),
        ("\"Just click the 'settings' button.\"", "d", "1", "1"),
        ("I hope you have fun using this mod!", "k", "2", "2"),
        ("- Swazy", "n", "1", "1"),
        ("\"Wait what did I just say?\"", "o", "1", "1"),
    ]));
    script
}

pub fn error(user_name: &str, message: &str) -> Vec<Line> {
    vec![
        Line::new("\"...\"", "c", "1", "1"),
        Line::new(format!("\"{user_name}?\""), "p", "1", "1"),
        Line::new("\"Well, this is a little embarrassing...\"", "m", "1", "1"),
        Line::new(
            "\"It's saying an error occurred, let me get you the details...\"",
            "f",
            "2",
            "1",
        ),
        Line::new(format!("\"It says: '{message}'\""), "h", "1", "1"),
        Line::new(
            "\"If you need any help don't forget to join the discord server!\"",
            "e",
            "2",
            "2",
        )
        .offering_discord(),
        Line::new("The application will now reset.", "a", "1", "1"),
    ]
}
