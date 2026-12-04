use super::search;

/// The names `query` finds in `names`, in result order.
fn found<'a>(query: &str, names: &[&'a str]) -> Vec<&'a str> {
    search(query, names.iter().copied())
        .into_iter()
        .map(|i| names[i])
        .collect()
}

const NAMES: &[&str] = &[
    "airhorn",
    "Air Horn (loud)",
    "bell",
    "explosion",
    "sad trombone",
    "Wilhelm scream",
];

#[test]
fn an_empty_query_finds_nothing() {
    assert!(found("", NAMES).is_empty());
    assert!(found("   ", NAMES).is_empty());
}

#[test]
fn the_exact_name_comes_first_then_starts_then_insides() {
    let names = ["kaboom", "boom box", "Boom", "a boomer"];
    assert_eq!(
        found("boom", &names),
        ["Boom", "boom box", "a boomer", "kaboom"]
    );
}

#[test]
fn part_of_a_name_finds_it_in_any_case_and_leaves_the_rest_out() {
    assert_eq!(found("HORN", NAMES), ["Air Horn (loud)", "airhorn"]);
    assert_eq!(found("trom", NAMES), ["sad trombone"]);
    assert_eq!(found("scream", NAMES), ["Wilhelm scream"]);
}

#[test]
fn words_of_the_query_are_found_in_any_order() {
    assert_eq!(found("horn air", NAMES), ["Air Horn (loud)", "airhorn"]);
    assert_eq!(found("loud horn", NAMES), ["Air Horn (loud)"]);
    // Every word must be there.
    assert!(found("horn bell", NAMES).is_empty());
}

#[test]
fn letters_left_out_still_find_the_name() {
    assert_eq!(found("explsn", NAMES), ["explosion"]);
    assert_eq!(found("wlhlm", NAMES), ["Wilhelm scream"]);
}

#[test]
fn a_typo_still_finds_the_name() {
    // Swapped, wrong, extra letters.
    assert_eq!(found("explosoin", NAMES), ["explosion"]);
    assert_eq!(found("trambone", NAMES), ["sad trombone"]);
    assert_eq!(found("screeam", NAMES), ["Wilhelm scream"]);
    // Two typos in a long word.
    assert_eq!(found("exploshun", NAMES), ["explosion"]);
}

#[test]
fn a_closer_match_beats_a_typo() {
    let names = ["bull", "bell"];
    assert_eq!(found("bell", &names), ["bell", "bull"]);
}

#[test]
fn names_that_do_not_match_are_left_out() {
    assert!(found("trumpet", NAMES).is_empty());
    assert!(found("xyz", NAMES).is_empty());
    // Short words get no typo: "bel" is in "bell", "bal" finds nothing.
    assert_eq!(found("bel", NAMES), ["bell"]);
    assert!(found("bal", NAMES).is_empty());
    // A one-letter typo is too much for a word of three.
    assert!(found("sxd", NAMES).is_empty());
    // Letters spread across the whole name are a coincidence, not a match.
    assert!(found("ae", NAMES).is_empty());
}

#[test]
fn equal_matches_keep_their_order() {
    let names = ["kaboom 3", "kaboom 1", "kaboom 2"];
    assert_eq!(found("boom", &names), names);
    let reversed = ["kaboom 2", "kaboom 1", "kaboom 3"];
    assert_eq!(found("boom", &reversed), reversed);
    // The same query twice gives the same order.
    assert_eq!(found("horn", NAMES), found("horn", NAMES));
}

/// Typical soundboard names (from the #15 review's probe).
const BOARD: &[&str] = &[
    "Air horn",
    "Bruh",
    "Vine boom",
    "Sad trombone",
    "Wilhelm scream",
    "Explosion",
    "Level up",
    "Game over",
    "Mario coin",
    "Mario jump",
    "Oof",
    "Windows XP startup",
    "Windows error",
    "Discord join",
    "Discord leave",
    "Rimshot",
    "Crickets",
    "Applause",
    "Laugh track",
    "Dramatic chipmunk",
    "Emotional damage",
    "John Cena",
    "Taco bell bong",
    "Metal pipe",
    "FBI open up",
    "Bonk",
    "Nope",
    "Yeet",
    "Among us",
    "Sus",
    "Fart",
    "Doorbell",
    "Phone ring",
    "Knock knock",
    "Ding",
    "Wrong answer",
    "Correct answer",
    "Countdown",
    "Boing",
    "Whoosh",
    "Pop",
    "Cash register",
    "Victory fanfare",
    "Fail horn",
    "Hello there",
    "Bell",
    "Yell",
    "Shell",
    "Wow",
    "Hallelujah",
    "Ahh",
    "Censor beep",
    "Tada",
    "Drum roll",
    "Record scratch",
    "Thunder",
    "Rain",
    "Cat meow",
    "Dog bark",
    "Bad to the bone",
    "Coffin dance",
    "Never gonna give you up",
    "Rickroll",
];

#[test]
fn a_word_does_not_find_unrelated_names_by_a_loose_typo() {
    assert_eq!(found("horn", BOARD), ["Air horn", "Fail horn"]);
    assert_eq!(found("rain", BOARD), ["Rain"]);
    assert_eq!(found("fart", BOARD), ["Fart"]);
    assert_eq!(found("nope", BOARD), ["Nope"]);
    assert_eq!(found("cena", BOARD), ["John Cena"]);
    assert_eq!(found("maro", BOARD), ["Mario coin", "Mario jump"]);
    // One wrong, missing or swapped letter still finds the name.
    assert_eq!(found("bull", BOARD), ["Taco bell bong", "Bell"]);
    assert_eq!(found("discrod", BOARD), ["Discord join", "Discord leave"]);
    assert_eq!(found("chipmonk", BOARD), ["Dramatic chipmunk"]);
    assert_eq!(found("aplause", BOARD), ["Applause"]);
    assert_eq!(
        found("wndows", BOARD),
        ["Windows XP startup", "Windows error"]
    );
}

#[test]
fn one_letter_finds_only_names_with_a_word_starting_with_it() {
    assert_eq!(found("o", BOARD), ["Oof", "Game over", "FBI open up"]);
    assert_eq!(
        found("b", BOARD),
        [
            "Bruh",
            "Bonk",
            "Boing",
            "Bell",
            "Bad to the bone",
            "Vine boom",
            "Taco bell bong",
            "Censor beep",
            "Dog bark"
        ]
    );
}
