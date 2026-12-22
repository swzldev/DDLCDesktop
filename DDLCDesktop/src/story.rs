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

/// What a character says when no model can answer. Each asks for another try, as that is
/// all there is to do.
pub fn offline(character: Character) -> Line {
    let all: [(&str, &str, &str, &str); 5] = match character {
        Character::Monika => [
            ("\"Ahaha... sorry, my mind went completely blank for a second. Could you try me again in a minute?\"", "n", "1", "1"),
            ("\"Hmm. Something between us feels a little slow right now. Give it a moment, okay?\"", "o", "1", "2"),
            ("\"I had the perfect thing to say, and it slipped away. Ask me again in a bit?\"", "l", "1", "1"),
            ("\"It's so quiet in here all of a sudden... Don't go anywhere. I just need a minute.\"", "m", "1", "1"),
            ("Monika taps her chin, searching for words that won't come yet.", "f", "2", "1"),
        ],
        Character::Yuri => [
            ("\"I... I'm sorry. My thoughts scattered before I could put them into words. Could you give me a minute?\"", "n", "2", "2"),
            ("\"It's strangely quiet in my head, like a page nobody has written on yet. Please, try me again in a little while.\"", "k", "1", "1"),
            ("\"S-sorry, I lost my train of thought. It wasn't you, I promise. Could you say that again in a moment?\"", "o", "1", "2"),
            ("\"May I pour myself some tea first? I'll have an answer for you in a minute. I just... need to gather myself.\"", "u", "1", "2"),
            ("Yuri opens her mouth to answer, then looks away, winding a strand of hair around her finger.", "n", "3", "3"),
        ],
        Character::Natsuki => [
            ("\"Ugh, I totally had something for that! Just... give me a minute, okay?\"", "g", "1", "2"),
            ("\"Don't look at me like that! My brain's taking a break. Ask me again in a bit.\"", "r", "2", "2"),
            ("\"H-hold on. I spaced out for a second. Say that again in a minute?\"", "u", "1", "1"),
            ("\"I'm not ignoring you, dummy. I just need a sec to think!\"", "f", "2", "1"),
            ("Natsuki puts her hands on her hips and frowns at nothing, clearly waiting for a word to come back to her.", "s", "2", "2"),
        ],
        Character::Sayori => [
            ("\"Ehehe... I totally forgot what I was going to say! Can you ask me again in a minute?\"", "l", "1", "1"),
            ("\"Uuu, my head's full of clouds right now. Give me a little bit, okay?\"", "p", "1", "1"),
            ("\"Wait, wait, I almost had it! ...Nope. Try me again in a minute?\"", "g", "2", "2"),
            ("\"Sorry! I think I need a snack before my brain works again. Just a minute!\"", "x", "1", "2"),
            ("Sayori tilts her head, smiling while she tries to remember what she wanted to say.", "l", "1", "1"),
        ],
    };
    let (saying, expression, left, right) = all[crate::util::random_below(5) as usize];
    Line::new(saying, expression, left, right)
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
