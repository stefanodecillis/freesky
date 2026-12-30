//! What of a transcript somebody has said.

/// Sounds people make without saying anything. "Yeah" is not among them: it answers questions.
const NO_WORDS: [&str; 14] = ["ah", "eh", "er", "ha", "haha", "hm", "hmm", "huh", "mhm", "mm", "mmm", "oh", "uh", "um"];

/// Empty if there was only noise.
pub(crate) fn words(transcript: &str) -> String {
    let text = without_marks(transcript);
    let text = text.trim();
    let said = |word: &str| {
        let word: String = word.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
        !word.is_empty() && !NO_WORDS.contains(&word.as_str())
    };
    if text.split_whitespace().any(said) { text.into() } else { String::new() }
}

/// The model says `<|nospeech|>` for noise.
fn without_marks(text: &str) -> String {
    let mut rest = text;
    let mut kept = String::new();
    while let Some((before, mark)) = rest.split_once("<|") {
        kept.push_str(before);
        let Some((_, after)) = mark.split_once("|>") else {
            rest = "";
            break;
        };
        rest = after;
    }
    kept + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_has_no_words() {
        for noise in
            ["", " ", "<|nospeech|>", "<|nospeech|>.", "Ha.", "Mm.", "Uh, um...", "Ha ha ha!", "- .", "<|nospe"]
        {
            assert_eq!(words(noise), "", "{noise:?}");
        }
    }

    #[test]
    fn what_was_said_stays_as_it_is() {
        for said in
            ["Open Safari.", "Sì, cancellalo.", "No.", "Yeah.", "Oh, stop!", "3", "カレンダーを開いて。", "a < b"]
        {
            assert_eq!(words(&format!(" {said} ")), said);
        }
        assert_eq!(words("<|nospeech|> Stop."), "Stop.");
    }
}
