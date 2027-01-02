//! What the model is told about the task so far.

use freesky_api::model::{Part, ToolCall, ToolResult, Turn, Usage};
use serde_json::Value;

use crate::tools::WRITE_DOWN;

/// Pictures are dropped in batches: removing one per turn would change the start of
/// every request and defeat the provider's prompt cache.
const MAX_PICTURES: usize = 6;
const KEEP_PICTURES: usize = 2;
const OLD_PICTURE: &str = "[an earlier picture, no longer kept]";
const MAX_EXCHANGES: usize = 60;
const KEEP_EXCHANGES: usize = 40;
const MAX_LOG_LINES: usize = 200;
/// Characters, about 15,000 tokens. The oldest go first.
const MAX_WRITTEN: usize = 60_000;

#[derive(Default)]
pub(crate) struct History {
    turns: Vec<Turn>,
    /// One line per action of exchanges that are no longer kept in full.
    log: Vec<String>,
    /// What the agent has written down in those exchanges, word for word.
    written: Vec<String>,
    /// How many turns came before the oldest picture or full text screen when history was last trimmed.
    steady: usize,
    /// Model turns and tokens spent on the current task.
    pub steps: u32,
    pub usage: Usage,
}

impl History {
    /// Adds to what the user side says next. Never two user turns in a row, which
    /// some providers reject.
    pub fn say(&mut self, parts: impl IntoIterator<Item = Part>) {
        match self.turns.last_mut() {
            Some(Turn::User(last) | Turn::ToolResults { then: last, .. }) => last.extend(parts),
            _ => self.turns.push(Turn::User(parts.into_iter().collect())),
        }
    }

    pub fn tell(&mut self, text: impl Into<String>) {
        self.say([Part::Text(text.into())]);
    }

    /// Records a reply together with what became of its calls, so that no call is
    /// ever left without a result.
    pub fn exchange(&mut self, text: String, calls: Vec<ToolCall>, state: Option<Value>, results: Vec<ToolResult>) {
        debug_assert!(calls.iter().map(|c| &c.id).eq(results.iter().map(|r| &r.call_id)));
        if text.is_empty() && calls.is_empty() {
            return;
        }
        let called = !calls.is_empty();
        self.turns.push(Turn::Assistant { text, calls, provider_state: state });
        if called {
            self.turns.push(Turn::ToolResults { results, then: vec![] });
        }
    }

    /// Everything so far, plus the present screen. That becomes part of the record only
    /// with [`History::say`], once a reply has arrived: a failed request leaves no trace.
    /// The counts are [`freesky_api::model::ModelRequest::steady`].
    pub fn request(&mut self, now: &[Part]) -> (Vec<Turn>, [usize; 2]) {
        let before = before_mutable(&self.turns);
        let dropped = self.drop_pictures(MAX_PICTURES, KEEP_PICTURES);
        let shortened = self.shorten_listings();
        if dropped || shortened {
            self.steady = before;
        }
        self.fold_old_exchanges();
        let mut asked = History { turns: self.turns.clone(), ..History::default() };
        asked.say(now.iter().cloned());
        let mut turns = asked.turns;
        if let Some(Turn::User(first)) = turns.first_mut() {
            for (title, lines) in
                [("Earlier steps, shortened", &self.log), ("What you have written down", &self.written)]
            {
                if !lines.is_empty() {
                    first.push(Part::Text(format!("[{title}]\n{}", lines.join("\n"))));
                }
            }
        }
        // The next trim changes nothing before the oldest picture or full text screen, and reads from
        // the cache what was marked there. So the last such place is named once more.
        let steady = [before_mutable(&turns), self.steady];
        (turns, steady)
    }

    pub fn forget_pictures(&mut self) {
        let before = before_mutable(&self.turns);
        if self.drop_pictures(0, 0) {
            self.steady = before;
        }
    }

    /// Old screens in words keep what was written there. In batches, for the same reason as pictures.
    fn shorten_listings(&mut self) -> bool {
        const MOST: usize = 14;
        const KEEP: usize = 4;
        let mut listings: Vec<&mut String> = self
            .turns
            .iter_mut()
            .filter_map(|turn| match turn {
                Turn::User(parts) | Turn::ToolResults { then: parts, .. } => Some(parts),
                Turn::Assistant { .. } => None,
            })
            .flatten()
            .filter_map(|part| match part {
                Part::Text(text) if text.starts_with(crate::listing::HEAD) => Some(text),
                _ => None,
            })
            .collect();
        if listings.len() > MOST {
            let old = listings.len() - KEEP;
            for text in &mut listings[..old] {
                **text = crate::listing::shortened(text);
            }
            return true;
        }
        false
    }

    fn drop_pictures(&mut self, limit: usize, keep: usize) -> bool {
        let mut pictures: Vec<&mut Part> = self
            .turns
            .iter_mut()
            .filter_map(|turn| match turn {
                Turn::User(parts) | Turn::ToolResults { then: parts, .. } => Some(parts),
                Turn::Assistant { .. } => None,
            })
            .flatten()
            .filter(|part| matches!(part, Part::Image(_)))
            .collect();
        if pictures.len() > limit {
            let old = pictures.len() - keep;
            for picture in &mut pictures[..old] {
                **picture = Part::Text(OLD_PICTURE.into());
            }
            return true;
        }
        false
    }

    /// What the user said is kept in full. The oldest replies shrink to a line per action.
    fn fold_old_exchanges(&mut self) {
        let replies = self.turns.iter().filter(|t| matches!(t, Turn::Assistant { .. })).count();
        if replies <= MAX_EXCHANGES {
            return;
        }
        // The first turn is about to change, so nothing comes again.
        self.steady = 0;
        let mut folding = replies - KEEP_EXCHANGES;
        let mut inside = false;
        for turn in std::mem::take(&mut self.turns) {
            match turn {
                Turn::Assistant { calls, .. } if folding > 0 => {
                    folding -= 1;
                    inside = true;
                    for call in calls {
                        let text = |name: &str| call.arguments.get(name).and_then(Value::as_str).unwrap_or_default();
                        if call.name == WRITE_DOWN {
                            self.written.push(format!("- {}", text("text")));
                        } else {
                            self.log.push(format!("- {} {}", call.name, text("why")).trim_end().to_string());
                        }
                    }
                }
                Turn::ToolResults { then, .. } if inside => {
                    inside = false;
                    // What the user said stays, our own remarks in brackets do not.
                    self.say(then.into_iter().filter(|p| matches!(p, Part::Text(t) if !t.starts_with('['))));
                }
                Turn::User(parts) => {
                    inside = false;
                    self.say(parts.into_iter().filter(|p| *p != Part::Text(OLD_PICTURE.into())));
                }
                other => {
                    inside = false;
                    self.turns.push(other);
                }
            }
        }
        let old = self.log.len().saturating_sub(MAX_LOG_LINES);
        self.log.drain(..old);
        let mut room = MAX_WRITTEN;
        let fits = |line: &&String| room.checked_sub(line.len()).inspect(|left| room = *left).is_some();
        let kept = self.written.iter().rev().take_while(fits).count();
        self.written.drain(..self.written.len() - kept);
    }
}

/// How many turns come before the first one with a picture or a full text listing.
fn before_mutable(turns: &[Turn]) -> usize {
    let mutable = |turn: &Turn| match turn {
        Turn::User(parts) | Turn::ToolResults { then: parts, .. } => parts.iter().any(|p| match p {
            Part::Image(_) => true,
            Part::Text(text) => text.starts_with(crate::listing::HEAD),
        }),
        Turn::Assistant { .. } => false,
    };
    turns.iter().position(mutable).unwrap_or(turns.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use freesky_api::EncodedImage;
    use serde_json::json;

    fn picture() -> Part {
        Part::Image(EncodedImage { mime: "image/jpeg", width: 1, height: 1, data: vec![1].into() })
    }

    fn exchange(history: &mut History, n: usize) {
        let call = ToolCall { id: n.to_string(), name: "click".into(), arguments: json!({"why": format!("step {n}")}) };
        let result = ToolResult { call_id: n.to_string(), name: "click".into(), text: "Done.".into(), is_error: false };
        history.exchange(String::new(), vec![call], None, vec![result]);
    }

    fn step(history: &mut History, n: usize) {
        exchange(history, n);
        history.say([picture()]);
    }

    fn pictures(turns: &[Turn]) -> usize {
        turns
            .iter()
            .flat_map(|t| match t {
                Turn::User(parts) | Turn::ToolResults { then: parts, .. } => parts.as_slice(),
                Turn::Assistant { .. } => &[],
            })
            .filter(|p| matches!(p, Part::Image(_)))
            .count()
    }

    #[test]
    fn long_tasks_stay_bounded_and_well_formed() {
        let mut history = History::default();
        history.tell("the instruction");
        history.say([picture()]);
        for n in 0..500 {
            step(&mut history, n);
            if n == 5 {
                history.tell("a correction");
            }
            let (turns, _) = history.request(&[]);
            assert!((1..=MAX_PICTURES).contains(&pictures(&turns)));
            assert!(turns.len() <= 2 * MAX_EXCHANGES + 2);
            assert!(matches!(turns[0], Turn::User(_)));
            for pair in turns.windows(2) {
                match pair {
                    [Turn::Assistant { calls, .. }, Turn::ToolResults { results, .. }] => {
                        assert!(calls.iter().map(|c| &c.id).eq(results.iter().map(|r| &r.call_id)));
                    }
                    [Turn::Assistant { calls, .. }, _] => assert!(calls.is_empty()),
                    [_, Turn::Assistant { .. }] => {}
                    _ => panic!("two user turns in a row"),
                }
            }
            let text = format!("{turns:?}");
            assert!(text.contains("the instruction") && text.contains(&format!("step {n}")));
            assert!(n < 5 || text.contains("a correction"));
        }
        history.forget_pictures();
        assert_eq!(pictures(&history.turns), 0);
        assert!(history.log.len() <= MAX_LOG_LINES);
    }

    /// What a provider has cached up to there is read again when the next pictures leave.
    #[test]
    fn the_start_stays_the_same_when_old_pictures_leave() {
        for displays in 1..=3 {
            let mut history = History::default();
            history.tell("the instruction");
            let now = vec![picture(); displays];
            let (mut before, mut steady_before) = history.request(&now);
            let (mut drops, mut folds) = (0, 0);
            for n in 0..300 {
                history.say(now.clone());
                exchange(&mut history, n);
                let (turns, steady) = history.request(&now);
                assert_eq!(pictures(&turns[..steady[0]]), 0);
                assert!(pictures(&turns[steady[0]..=steady[0]]) > 0);
                if turns.len() < before.len() {
                    folds += 1;
                    assert_eq!(steady[1], 0);
                } else if steady[0] != steady_before[0] {
                    drops += 1;
                    assert_eq!(steady[1], steady_before[0], "{displays} displays, step {n}");
                } else {
                    assert_eq!(steady[1], steady_before[1]);
                }
                assert_eq!(turns[..steady[1]], before[..steady[1]], "{displays} displays, step {n}");
                (before, steady_before) = (turns, steady);
            }
            assert!(drops > 30 && folds > 10, "{drops} {folds}");

            history.forget_pictures();
            let (turns, steady) = history.request(&now);
            assert_eq!(steady, [turns.len() - 1, steady_before[0]]);
            assert_eq!(turns[..steady[1]], before[..steady[1]]);
        }
    }

    #[test]
    fn what_was_written_down_outlasts_the_steps() {
        let mut history = History::default();
        let write = |history: &mut History, id: usize, text: &str| {
            let call = ToolCall { id: id.to_string(), name: WRITE_DOWN.into(), arguments: json!({"text": text}) };
            let result =
                ToolResult { call_id: id.to_string(), name: WRITE_DOWN.into(), text: "Ok.".into(), is_error: false };
            history.exchange(String::new(), vec![call], None, vec![result]);
        };
        history.tell("the instruction");
        write(&mut history, 1000, "Anna owes 340 euro");
        for n in 0..400 {
            step(&mut history, n);
            let told = format!("{:?}", history.request(&[]).0);
            assert_eq!(told.matches("Anna owes 340 euro").count(), 1, "after {n} steps");
        }
        assert!(!format!("{:?}", history.log).contains(WRITE_DOWN));

        for n in 0..200 {
            write(&mut history, n, &"è".repeat(1000));
            history.request(&[]);
        }
        let kept: usize = history.written.iter().map(String::len).sum();
        assert!((MAX_WRITTEN / 2..=MAX_WRITTEN).contains(&kept), "{kept}");
    }

    #[test]
    fn old_text_listings_shorten_in_batches_while_preserving_cached_prefix() {
        let mut history = History::default();
        history.tell("the instruction");
        let listing = |n: usize| {
            Part::Text(format!(
                "{} after your last reply. Active window: \"App {n}\"]\n[1] button Step {n}",
                crate::listing::HEAD
            ))
        };
        let full_count = |turns: &[Turn]| {
            turns
                .iter()
                .flat_map(|t| match t {
                    Turn::User(parts) | Turn::ToolResults { then: parts, .. } => parts.as_slice(),
                    Turn::Assistant { .. } => &[],
                })
                .filter(|p| matches!(p, Part::Text(t) if t.starts_with(crate::listing::HEAD)))
                .count()
        };
        let (mut before, mut steady_before) = history.request(&[listing(0)]);
        let mut shortens = 0;
        for n in 0..40 {
            let now = [listing(n)];
            history.say(now);
            exchange(&mut history, n);
            let next = [listing(n + 1)];
            let (turns, steady) = history.request(&next);
            assert!(full_count(&turns) <= 15, "step {n}: {}", full_count(&turns));
            if steady[0] != steady_before[0] && turns.len() >= before.len() {
                shortens += 1;
                assert_eq!(steady[1], steady_before[0], "step {n}");
            }
            assert_eq!(turns[..steady[1]], before[..steady[1]], "step {n}");
            (before, steady_before) = (turns, steady);
        }
        assert!(shortens >= 2, "expected multiple shortening batches, got {shortens}");
        let all_text = format!("{before:?}");
        assert!(all_text.contains("[An earlier screen, shortened]"));
    }
}
