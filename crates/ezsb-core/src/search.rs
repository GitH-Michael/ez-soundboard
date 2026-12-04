//! Fuzzy search over sound names, for the search box.
//!
//! Hand-written, no crate: a query is split into words, and every word must be found in a
//! name, in any order and any case. A word is found, best first, as the whole name, at the
//! start of the name, at the start of a word in it, anywhere in it, with letters left out
//! of it (`explsn` finds "explosion"), or with a typo (one wrong, missing, extra or swapped
//! letter in a word of four letters or more, two from eight on: `explosoin`; a typo match
//! starts at a word start, and under five letters is a whole word). One letter finds only
//! names with a word starting with it. Names that
//! score the same keep the order they came in, so results don't jump around.

/// The indices of the `names` that match `query`, best match first; names that match
/// equally well keep their order in `names`. An empty query matches nothing.
pub fn search<'a>(query: &str, names: impl IntoIterator<Item = &'a str>) -> Vec<usize> {
    let terms: Vec<Vec<char>> = query.split_whitespace().map(lower).collect();
    if terms.is_empty() {
        return Vec::new();
    }
    let whole = terms.join(&' ');
    let mut found: Vec<(Score, usize)> = names
        .into_iter()
        .enumerate()
        .filter_map(|(i, name)| score(&terms, &whole, &lower(name)).map(|s| (s, i)))
        .collect();
    // A stable sort: equal scores stay in input order.
    found.sort_by_key(|&(score, _)| score);
    found.into_iter().map(|(_, i)| i).collect()
}

/// Lower is better: how the words were found (summed over the words), then how loosely
/// (letters skipped, typos).
type Score = (u32, u32);

/// How `term` was found in a name: the first number of the [`Score`].
const EXACT: u32 = 0;
const PREFIX: u32 = 1;
const WORD_PREFIX: u32 = 2;
const INSIDE: u32 = 3;
const SPREAD: u32 = 4;
const TYPO: u32 = 5;

fn lower(s: &str) -> Vec<char> {
    s.chars().flat_map(char::to_lowercase).collect()
}

fn score(terms: &[Vec<char>], whole: &[char], name: &[char]) -> Option<Score> {
    if trimmed_words(name).eq(whole.split(|c| *c == ' ')) {
        return Some((EXACT, 0));
    }
    terms.iter().try_fold((0, 0), |(kind, loose), term| {
        let (k, l) = find(term, name)?;
        Some((kind + k, loose + l))
    })
}

/// The name's words, as the query is split (so "air  horn" is the query "air horn").
fn trimmed_words(name: &[char]) -> impl Iterator<Item = &[char]> {
    name.split(|c| c.is_whitespace()).filter(|w| !w.is_empty())
}

fn find(term: &[char], name: &[char]) -> Option<Score> {
    if name.starts_with(term) {
        return Some((PREFIX, 0));
    }
    let starts = (1..name.len()).filter(|&i| !name[i - 1].is_alphanumeric());
    if starts.clone().any(|i| name[i..].starts_with(term)) {
        return Some((WORD_PREFIX, 0));
    }
    if term.len() < 2 {
        // One letter anywhere is in most names: only a word starting with it counts.
        return None;
    }
    if name.windows(term.len()).any(|w| w == term) {
        return Some((INSIDE, 0));
    }
    if let Some(skipped) = spread(term, name) {
        return Some((SPREAD, skipped));
    }
    let allowed = match term.len() {
        0..4 => 0,
        4..8 => 1,
        _ => 2,
    };
    let typos = if term.len() < 5 {
        // A short word with a typo must be a whole word of the name: "bull" is "bell",
        // but "cena" isn't "censor".
        trimmed_words(name)
            .map(|word| {
                let word: Vec<char> = word
                    .iter()
                    .copied()
                    .filter(|c| c.is_alphanumeric())
                    .collect();
                typos(term, &word, true)
            })
            .min()
            .unwrap_or(u32::MAX)
    } else {
        typos(term, name, false)
    };
    (typos <= allowed).then_some((TYPO, typos))
}

/// The fewest letters skipped to find `term`'s letters in order in `name`, if they are
/// there at all and no more letters are skipped than found (more is a coincidence).
fn spread(term: &[char], name: &[char]) -> Option<u32> {
    if term.len() < 2 {
        return None;
    }
    let mut best = None;
    // Like a typo, the first letter must start a word ("horn" isn't in "pHOne RiNg").
    let word_start = |i: usize| i == 0 || !name[i - 1].is_alphanumeric();
    for start in (0..name.len()).filter(|&i| name[i] == term[0] && word_start(i)) {
        let mut next = 1;
        let mut end = start;
        for (i, c) in name.iter().enumerate().skip(start + 1) {
            if next == term.len() {
                break;
            }
            if *c == term[next] {
                next += 1;
                end = i;
            }
        }
        if next < term.len() {
            break; // Starting later finds no more.
        }
        let skipped = end + 1 - start - term.len();
        best = Some(best.map_or(skipped, |b: usize| b.min(skipped)));
    }
    best.filter(|&s| s <= term.len())
        .map(|s| u32::try_from(s).unwrap_or(u32::MAX))
}

/// The fewest one-letter edits (change, add, drop, swap two neighbours) that make `term`
/// appear at the start of a word in `name` (a typo found mid-word is a coincidence:
/// "fart" in "startup"). With `whole`, the match must also end where `name` ends.
fn typos(term: &[char], name: &[char], whole: bool) -> u32 {
    let (m, n) = (term.len(), name.len());
    // rows[i][j]: edits to turn term[..i] into some text ending at name[..j]. Row 0 is
    // zero where a word starts, so the match starts there; elsewhere out of reach.
    let mut rows = vec![vec![0usize; n + 1]; m + 1];
    for j in 1..=n {
        if name[j - 1].is_alphanumeric() {
            rows[0][j] = m + 1;
        }
    }
    for (i, row) in rows.iter_mut().enumerate() {
        row[0] = i;
    }
    for i in 1..=m {
        for j in 1..=n {
            let change = usize::from(term[i - 1] != name[j - 1]);
            let mut best = (rows[i - 1][j] + 1)
                .min(rows[i][j - 1] + 1)
                .min(rows[i - 1][j - 1] + change);
            if i > 1 && j > 1 && term[i - 1] == name[j - 2] && term[i - 2] == name[j - 1] {
                best = best.min(rows[i - 2][j - 2] + 1);
            }
            rows[i][j] = best;
        }
    }
    let fewest = if whole {
        rows[m][n]
    } else {
        rows[m].iter().copied().min().unwrap_or(m)
    };
    u32::try_from(fewest).unwrap_or(u32::MAX)
}

#[cfg(test)]
#[path = "search_tests.rs"]
mod tests;
