//! Mapping between the descriptive expression/pose names the AI uses and the sprite file
//! codes from the game. A single table per character drives both the lookup *and* the
//! lists advertised in the system prompt, so they can never drift apart.

use super::Character;

pub struct Expression {
    pub name: &'static str,
    pub code: &'static str,
    /// Whether the expression is offered to the AI in the system prompt.
    pub advertised: bool,
}

pub struct Pose {
    pub name: &'static str,
    pub left: &'static str,
    pub right: &'static str,
}

pub struct Profile {
    pub expressions: &'static [Expression],
    pub poses: &'static [Pose],
}

pub const DEFAULT_EXPRESSION: &str = "a";
pub const DEFAULT_POSE: &str = "1";
/// Drawn as one image for the whole body instead of two halves: Yuri turned aside (only the
/// heads from [`turned_head`] fit), Natsuki with her arms crossed, and Monika and Sayori with
/// the face already painted in (see [`leaning_sprite`] and [`tapping_sprite`]).
pub const WHOLE_POSE: &str = "3";

/// Monika leaning forward: smiling, or talking with a worried look.
pub fn leaning_sprite(expression: &str) -> &'static str {
    match expression {
        "c" | "d" | "f" | "g" | "h" | "i" | "o" | "p" | "r" => "3b",
        _ => "3a",
    }
}

/// Sayori tapping her fingertips together: laughing or pouting, at you or looking away.
pub fn tapping_sprite(expression: &str) -> &'static str {
    match expression {
        "d" | "l" | "s" | "y" => "3b",
        "b" | "f" | "g" | "h" | "i" | "j" | "m" | "n" | "p" | "w" => "3c",
        "e" | "k" | "o" | "u" | "v" => "3d",
        _ => "3a",
    }
}

/// The head drawn from the side that comes closest to an expression.
pub fn turned_head(expression: &str) -> &'static str {
    match expression {
        "c" | "d" | "e2" | "m" | "s" | "u" | "y1" | "y3" | "y5" => "e2", // blushing, smiling
        "c2" | "w" | "y6" => "c2",                               // hiding her face
        "d2" | "n" | "p" | "q" | "t" | "y2" | "y4" => "d2",      // nervous
        "b2" | "g" | "h" | "k" | "l" | "o" | "r" | "v" | "y7" => "b2", // eyes elsewhere
        _ => "a2",
    }
}

impl Profile {
    /// Sprite code for an expression name, falling back to the default expression.
    pub fn expression_code(&self, name: &str) -> &'static str {
        self.expressions
            .iter()
            .find(|e| e.name == name)
            .map_or(DEFAULT_EXPRESSION, |e| e.code)
    }

    /// `(left, right)` arm sprite codes for a pose name.
    pub fn pose_codes(&self, name: &str) -> Option<(&'static str, &'static str)> {
        self.poses
            .iter()
            .find(|p| p.name == name)
            .map(|p| (p.left, p.right))
    }

    /// `[a,b,c]` list of expression names for the system prompt.
    pub fn expression_list(&self) -> String {
        let names: Vec<_> = self
            .expressions
            .iter()
            .filter(|e| e.advertised)
            .map(|e| e.name)
            .collect();
        format!("[{}]", names.join(","))
    }

    /// Expression names offered to the model.
    pub fn expression_names(&self) -> Vec<&'static str> {
        self.expressions
            .iter()
            .filter(|e| e.advertised)
            .map(|e| e.name)
            .collect()
    }

    /// Pose names offered to the model.
    pub fn pose_names(&self) -> Vec<&'static str> {
        self.poses.iter().map(|p| p.name).collect()
    }

    /// `[a,b,c]` list of pose names for the system prompt.
    pub fn pose_list(&self) -> String {
        let names: Vec<_> = self.poses.iter().map(|p| p.name).collect();
        format!("[{}]", names.join(","))
    }
}

const fn e(name: &'static str, code: &'static str) -> Expression {
    Expression {
        name,
        code,
        advertised: true,
    }
}

const fn hidden(name: &'static str, code: &'static str) -> Expression {
    Expression {
        name,
        code,
        advertised: false,
    }
}

const fn p(name: &'static str, left: &'static str, right: &'static str) -> Pose {
    Pose { name, left, right }
}

static MONIKA: Profile = Profile {
    expressions: &[
        e("smile", "a"),
        e("open_smile", "b"),
        e("neutral", "c"),
        e("neutral_open", "d"),
        e("soft_smile", "e"),
        e("neutral_raised", "f"),
        e("neutral_open_raised", "g"),
        e("serious", "h"),
        e("serious_open", "i"),
        e("warm_smile", "j"),
        e("joyful", "k"),
        e("nervous_laugh", "l"),
        e("nervous_smile", "m"),
        e("awkward_laugh", "n"),
        e("nervous", "o"),
        e("nervous_open", "p"),
        e("relaxed", "q"),
        e("open_relaxed", "r"),
    ],
    poses: &[
        p("neutral", "1", "1"),
        p("one_hand_hip", "1", "2"),
        p("one_hand_finger_point", "2", "1"),
        p("hip_point", "2", "2"),
        p("leaning_forward", WHOLE_POSE, WHOLE_POSE),
    ],
};

static YURI: Profile = Profile {
    expressions: &[
        e("smile", "a"),
        hidden("head_tilt_look_forward", "a2"),
        e("open_smile", "b"),
        hidden("head_tilt_look_away", "b2"),
        e("warm_smile", "c"),
        hidden("head_tilt_face_red", "c2"),
        e("joyful", "d"),
        hidden("head_tilt_nervous", "d2"),
        e("ooh", "e"),
        hidden("head_tilt_face_red_smile", "e2"),
        e("amazed", "f"),
        e("serious", "g"),
        e("serious_open_slightly", "h"),
        e("eyes_dilated_open", "hisui"),
        e("serious_smile", "i"),
        e("serious_open_wide", "j"),
        e("breathe_eyes_closed", "k"),
        e("breathe_eyes_closed_2", "l"),
        e("smile_eyes_closed", "m"),
        e("nervous", "n"),
        e("nervous_look_away", "o"),
        e("distraught", "p"),
        e("nervous_laugh", "q"),
        e("angry_serious", "r"),
        e("relieved", "s"),
        e("nervous_breath", "t"),
        e("soft_smile", "u"),
        e("hesitant_worry", "v"),
        e("relieved_breath", "w"),
        e("obsessive_eyes_joy", "y1"),
        e("obsessive_nervous", "y2"),
        e("obsessive_manic_delight", "y3"),
        e("obsessive_ooh", "y4"),
        e("overjoyed", "y5"),
        e("soft_hesitation", "y6"),
        e("obsessive_angry", "y7"),
    ],
    poses: &[
        p("neutral", "1", "1"),
        p("one_arm_at_chest", "1", "2"),
        p("chest_hand_fidget", "2", "2"),
        p("turned_aside_playing_with_hair", WHOLE_POSE, WHOLE_POSE),
    ],
};

static NATSUKI: Profile = Profile {
    expressions: &[
        e("smile", "a"),
        e("talk", "b"),
        e("mouth_open", "c"),
        e("smile_open", "d"),
        e("talk_serious", "e"),
        e("frustrated", "f"),
        e("annoyed", "g"),
        e("flustered_open", "h"),
        e("flustered", "i"),
        e("smile_sincere", "j"),
        e("talk_sincere", "k"),
        e("joyful", "l"),
        e("concerned_open", "m"),
        e("concerned", "n"),
        e("angry", "o"),
        e("shout", "p"),
        e("look_away_open", "q"),
        e("look_away_angry", "r"),
        e("look_away", "s"),
        e("scream", "scream"),
        e("cool_smile_open", "t"),
        e("concerned_look_away", "u"),
        e("cute_moan", "v"),
        e("talk_eyes_closed", "w"),
        e("angry_eyes_closed", "x"),
        e("smartass", "y"),
        e("overjoyed", "z"),
        // Head turned to the side. In casual clothes "2t*" becomes "2bt*".
        e("turned_pout", "2ta"),
        e("turned_eyes_closed", "2tb"),
        e("turned_talk_eyes_closed", "2tc"),
        e("turned_tearful_eyes_closed", "2td"),
        e("turned_tearful_talk", "2te"),
        e("turned_cry_eyes_closed", "2tf"),
        e("turned_tearful", "2tg"),
        e("turned_cry", "2th"),
        e("turned_cry_talk", "2ti"),
    ],
    poses: &[
        p("neutral", "1", "1"),
        p("left_hand_hip", "2", "1"),
        p("right_hand_hip", "1", "2"),
        p("hands_on_hips", "2", "2"),
        p("arms_crossed", WHOLE_POSE, WHOLE_POSE),
    ],
};

static SAYORI: Profile = Profile {
    expressions: &[
        e("smile", "a"),
        e("neutral", "b"),
        e("talk", "c"),
        e("smile_sincere", "d"),
        e("hesitant", "e"),
        e("concern", "f"),
        e("concern_open", "g"),
        e("concern_talk", "h"),
        e("serious", "i"),
        e("serious_talk", "j"),
        e("soft_sorrow", "k"),
        e("nervous_laugh", "l"),
        e("surprised", "m"),
        e("amazed_ooh", "n"),
        e("serious_nervous", "o"),
        e("cute_moan", "p"),
        e("warm_smile", "q"),
        e("joyful", "r"),
        e("joyful_blush", "s"),
        e("sincere_cry", "t"),
        e("sad_cry", "u"),
        e("cry_blush", "v"),
        e("cry", "w"),
        e("happy", "x"),
        e("smile_sincere_blush", "y"),
    ],
    // The original lookup table used "*_arm_raised" while the prompt advertised
    // "*_hand_raised", so Sayori's raised poses could never be selected. The table and the
    // prompt are now the same list.
    poses: &[
        p("neutral", "1", "1"),
        p("left_hand_raised", "2", "1"),
        p("right_hand_raised", "1", "2"),
        p("hands_raised", "2", "2"),
        p("tapping_fingers_together", WHOLE_POSE, WHOLE_POSE),
    ],
};

pub fn profile(character: Character) -> &'static Profile {
    match character {
        Character::Monika => &MONIKA,
        Character::Yuri => &YURI,
        Character::Natsuki => &NATSUKI,
        Character::Sayori => &SAYORI,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_lists_match_original() {
        assert_eq!(
            profile(Character::Monika).pose_list(),
            "[neutral,one_hand_hip,one_hand_finger_point,hip_point,leaning_forward]"
        );
        assert_eq!(
            profile(Character::Yuri).expression_list(),
            "[smile,open_smile,warm_smile,joyful,ooh,amazed,serious,serious_open_slightly,\
             eyes_dilated_open,serious_smile,serious_open_wide,breathe_eyes_closed,\
             breathe_eyes_closed_2,smile_eyes_closed,nervous,nervous_look_away,distraught,\
             nervous_laugh,angry_serious,relieved,nervous_breath,soft_smile,hesitant_worry,relieved_breath,\
             obsessive_eyes_joy,obsessive_nervous,obsessive_manic_delight,obsessive_ooh,\
             overjoyed,soft_hesitation,obsessive_angry]"
        );
    }

    #[test]
    fn lookups_fall_back() {
        let m = profile(Character::Monika);
        assert_eq!(m.expression_code("joyful"), "k");
        assert_eq!(m.expression_code("does_not_exist"), "a");
        assert_eq!(m.pose_codes("one_hand_hip"), Some(("1", "2")));
        assert_eq!(m.pose_codes("nope"), None);
    }
}
