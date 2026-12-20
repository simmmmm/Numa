fn paragraphs(text: &str) -> Vec<&str> {
    text.split("\n\n").map(str::trim).filter(|one| !one.is_empty()).collect()
}

pub fn merge(agreed: Option<&str>, later: &str, earlier: &str) -> String {
    let same = |a: &str, b: &str| a.trim() == b.trim();
    match agreed {
        _ if same(later, earlier) => return later.to_string(),
        _ if earlier.trim().is_empty() && agreed.is_none_or(|agreed| !same(agreed, later)) => return later.to_string(),
        _ if later.trim().is_empty() && agreed.is_none_or(|agreed| !same(agreed, earlier)) => {
            return earlier.to_string()
        }
        Some(agreed) if same(agreed, later) => return earlier.to_string(),
        Some(agreed) if same(agreed, earlier) => return later.to_string(),
        _ => {}
    }
    let was = agreed.map(paragraphs).unwrap_or_default();
    let (late, early) = (paragraphs(later), paragraphs(earlier));

    let mut merged: Vec<&str> =
        late.iter().copied().filter(|one| !(was.contains(one) && !early.contains(one))).collect();

    let mut after: Option<&str> = None;
    for one in &early {
        if !merged.contains(one) && !was.contains(one) {
            let mut at = after.and_then(|before| merged.iter().position(|have| *have == before)).map_or(0, |at| at + 1);
            if after.is_none() || at > 0 {
                while at < merged.len() && !was.contains(&merged[at]) && !early.contains(&merged[at]) {
                    at += 1;
                }
            } else {
                at = merged.len();
            }
            merged.insert(at, one);
        }
        after = Some(one);
    }
    merged.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::merge;

    #[test]
    fn a_paragraph_changed_on_one_side_takes_that_side() {
        let was = "Fog over Pena.\n\nTrain at six.";
        let ours = "Fog over Pena until noon.\n\nTrain at six.";
        let theirs = "Fog over Pena.\n\nTrain at six.\n\nTom slept.";
        assert_eq!(merge(Some(was), theirs, ours), "Fog over Pena until noon.\n\nTrain at six.\n\nTom slept.");
        assert_eq!(merge(Some(was), ours, theirs), "Fog over Pena until noon.\n\nTrain at six.\n\nTom slept.");
    }

    #[test]
    fn a_paragraph_changed_on_both_keeps_both_the_later_first() {
        let was = "Fog.\n\nTrain at six.";
        let later = "Fog until noon.\n\nTrain at six.";
        let earlier = "Thick fog.\n\nTrain at six.";
        assert_eq!(merge(Some(was), later, earlier), "Fog until noon.\n\nThick fog.\n\nTrain at six.");
    }

    #[test]
    fn a_paragraph_taken_out_on_one_side_goes() {
        let was = "One.\n\nTwo.\n\nThree.";
        assert_eq!(merge(Some(was), "One.\n\nThree.", "One.\n\nTwo.\n\nThree.\n\nFour."), "One.\n\nThree.\n\nFour.");
    }

    #[test]
    fn with_nothing_agreed_no_words_are_lost_and_none_twice() {
        assert_eq!(merge(None, "A.\n\nB.", "A.\n\nC."), "A.\n\nB.\n\nC.");
        assert_eq!(merge(None, "A.\n\nB.", "B."), "A.\n\nB.");
        assert_eq!(merge(None, "", "Only mine."), "Only mine.");
    }

    #[test]
    fn a_merge_never_cuts_and_a_second_round_changes_nothing() {
        let (long, other) = ("x".repeat(90_000), "y".repeat(90_000));
        let merged = merge(Some("start"), &long, &other);
        assert_eq!(merged.chars().count(), 180_002, "both whole, past the limit");
        assert_eq!(merge(Some(&merged), &merged, &merged), merged);

        assert_eq!(merge(Some("start"), &long, &other), merged);
    }

    #[test]
    fn one_side_emptied_a_text_the_other_left_alone() {
        assert_eq!(merge(Some("Words."), "", "Words."), "");
        assert_eq!(merge(Some("Words."), "Words.", ""), "");
        assert_eq!(merge(Some("Words."), "", "Words, changed."), "Words, changed.");
    }
}
