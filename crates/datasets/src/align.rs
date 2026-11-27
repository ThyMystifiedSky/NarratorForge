//! Aligning two long word sequences: find rare runs of words that occur once in each
//! (anchors), keep the longest set that is in the same order, and solve the short gaps
//! between them exactly. Memory and time stay small even for a long novel.

use std::collections::HashMap;

/// Largest gap solved by dynamic programming (cells).
const MAX_CELLS: usize = 4_000_000;

/// For every word of `book`, the index of the identical word of `spoken` it aligns with.
/// Matches are strictly increasing in both sequences.
pub fn align(book: &[String], spoken: &[String]) -> Vec<Option<usize>> {
    let mut matches = vec![None; book.len()];
    solve(book, spoken, 0, 0, 5, &mut matches);
    matches
}

fn solve(
    book: &[String],
    spoken: &[String],
    book_at: usize,
    spoken_at: usize,
    ngram: usize,
    out: &mut [Option<usize>],
) {
    if book.is_empty() || spoken.is_empty() {
        return;
    }
    if book.len().saturating_mul(spoken.len()) <= MAX_CELLS {
        dynamic(book, spoken, book_at, spoken_at, out);
        return;
    }
    let anchors = ordered_anchors(book, spoken, ngram);
    if anchors.is_empty() {
        // Try shorter runs; if nothing is shared at all, leave the region unmatched.
        if ngram > 1 {
            solve(book, spoken, book_at, spoken_at, ngram - 1, out);
        }
        return;
    }
    let (mut i, mut j) = (0, 0);
    for (a, b) in anchors {
        // Anchors may overlap; each word is used once.
        if a < i || b < j {
            continue;
        }
        solve(
            &book[i..a],
            &spoken[j..b],
            book_at + i,
            spoken_at + j,
            ngram,
            out,
        );
        for k in 0..ngram {
            out[book_at + a + k] = Some(spoken_at + b + k);
        }
        (i, j) = (a + ngram, b + ngram);
    }
    solve(
        &book[i..],
        &spoken[j..],
        book_at + i,
        spoken_at + j,
        ngram,
        out,
    );
}

/// Positions of runs of `n` words that occur exactly once on each side, reduced to the
/// longest chain increasing in both.
fn ordered_anchors(book: &[String], spoken: &[String], n: usize) -> Vec<(usize, usize)> {
    if book.len() < n || spoken.len() < n {
        return Vec::new();
    }
    fn unique(words: &[String], n: usize) -> HashMap<&[String], Option<usize>> {
        let mut seen: HashMap<&[String], Option<usize>> = HashMap::new();
        for (at, run) in words.windows(n).enumerate() {
            seen.entry(run)
                .and_modify(|e| *e = None)
                .or_insert(Some(at));
        }
        seen
    }
    let other = unique(spoken, n);
    let mut pairs: Vec<(usize, usize)> = unique(book, n)
        .into_iter()
        .filter_map(|(run, at)| Some((at?, (*other.get(run)?)?)))
        .collect();
    pairs.sort_unstable();

    // Longest increasing subsequence on the spoken position.
    let mut tails: Vec<usize> = Vec::new();
    let mut previous = vec![usize::MAX; pairs.len()];
    for (index, &(_, b)) in pairs.iter().enumerate() {
        let slot = tails.partition_point(|&t| pairs[t].1 < b);
        if slot > 0 {
            previous[index] = tails[slot - 1];
        }
        if slot == tails.len() {
            tails.push(index);
        } else {
            tails[slot] = index;
        }
    }
    let mut chain = Vec::with_capacity(tails.len());
    let mut at = tails.last().copied();
    while let Some(index) = at {
        chain.push(pairs[index]);
        at = (previous[index] != usize::MAX).then(|| previous[index]);
    }
    chain.reverse();
    chain
}

/// Longest common subsequence, preferring matches that stay together.
fn dynamic(
    book: &[String],
    spoken: &[String],
    book_at: usize,
    spoken_at: usize,
    out: &mut [Option<usize>],
) {
    let (n, m) = (book.len(), spoken.len());
    let width = m + 1;
    // score[i][j]: best score for book[i..] against spoken[j..].
    let mut score = vec![0_u32; (n + 1) * width];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            let skip = score[(i + 1) * width + j].max(score[i * width + j + 1]);
            score[i * width + j] = if book[i] == spoken[j] {
                // A match weighs far more than the bonus for continuing a run.
                let run = u32::from(i + 1 < n && j + 1 < m && book[i + 1] == spoken[j + 1]);
                skip.max(score[(i + 1) * width + j + 1] + 100 + run)
            } else {
                skip
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        let current = score[i * width + j];
        let run = u32::from(i + 1 < n && j + 1 < m && book[i + 1] == spoken[j + 1]);
        if book[i] == spoken[j] && current == score[(i + 1) * width + j + 1] + 100 + run {
            out[book_at + i] = Some(spoken_at + j);
            i += 1;
            j += 1;
        } else if current == score[(i + 1) * width + j] {
            i += 1;
        } else {
            j += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<String> {
        text.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn matches_around_substitutions_insertions_and_omissions() {
        let book = words("the old man crossed the river at dawn with his dog");
        let spoken = words("chapter one the old man crossed a river at at dawn with dog");
        let got = align(&book, &spoken);
        let matched: Vec<_> = book
            .iter()
            .zip(&got)
            .filter(|(_, m)| m.is_some())
            .map(|(w, _)| w.as_str())
            .collect();
        assert_eq!(matched, words("the old man crossed river at dawn with dog"));
        assert_eq!(got[0], Some(2), "the credits before it are skipped");
        assert_eq!(got[4], None, "'the' was read as 'a'");
    }

    /// A deterministic stream of words from a small vocabulary, like real prose.
    fn prose(count: usize, mut seed: u64) -> Vec<String> {
        (0..count)
            .map(|_| {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                format!("w{}", (seed >> 33) % 800)
            })
            .collect()
    }

    #[test]
    fn a_novel_length_book_with_unread_front_matter_aligns_quickly() {
        let story = prose(120_000, 7);
        let mut book = prose(2_000, 99); // front matter the narrator skips
        book.extend_from_slice(&story);
        let mut spoken = prose(40, 5); // opening credits
        for (at, word) in story.iter().enumerate() {
            match at % 97 {
                13 => spoken.push("misheard".into()),
                29 => {}
                _ => spoken.push(word.clone()),
            }
        }
        let started = std::time::Instant::now();
        let got = align(&book, &spoken);
        assert!(started.elapsed().as_secs() < 30, "{:?}", started.elapsed());
        let matched = got[2_000..].iter().flatten().count();
        assert!(matched > story.len() * 96 / 100, "{matched}");
        let order: Vec<usize> = got.iter().flatten().copied().collect();
        assert!(order.windows(2).all(|w| w[0] < w[1]), "matches never cross");
        for (index, m) in got.iter().enumerate() {
            if let Some(m) = m {
                assert_eq!(book[index], spoken[*m]);
            }
        }
    }

    #[test]
    fn unrelated_or_empty_input_matches_nothing_much() {
        assert!(align(&[], &words("a b")).is_empty());
        assert_eq!(align(&words("a b"), &[]), [None, None]);
        let got = align(&words("alpha beta gamma"), &words("delta epsilon"));
        assert!(got.iter().all(Option::is_none));
    }
}
