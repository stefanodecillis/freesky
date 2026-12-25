//! What the model is told about the task so far.

use freesky_api::model::{Part, ToolCall, ToolResult, Turn, Usage};
use serde_json::Value;

/// Pictures are dropped in batches: removing one per turn would change the start of
/// every request and defeat the provider's prompt cache.
const MAX_PICTURES: usize = 6;
const KEEP_PICTURES: usize = 2;
const OLD_PICTURE: &str = "[an earlier picture, no longer kept]";
const MAX_EXCHANGES: usize = 60;
const KEEP_EXCHANGES: usize = 40;
const MAX_LOG_LINES: usize = 200;

#[derive(Default)]
pub(crate) struct History {
    turns: Vec<Turn>,
    /// One line per action of exchanges that are no longer kept in full.
    log: Vec<String>,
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
    pub fn request(&mut self, now: &[Part]) -> Vec<Turn> {
        self.drop_pictures(MAX_PICTURES, KEEP_PICTURES);
        self.fold_old_exchanges();
        let mut asked = History { turns: self.turns.clone(), ..History::default() };
        asked.say(now.iter().cloned());
        let mut turns = asked.turns;
        if !self.log.is_empty()
            && let Some(Turn::User(first)) = turns.first_mut()
        {
            first.push(Part::Text(format!("[Earlier steps, shortened]\n{}", self.log.join("\n"))));
        }
        turns
    }

    pub fn forget_pictures(&mut self) {
        self.drop_pictures(0, 0);
    }

    fn drop_pictures(&mut self, limit: usize, keep: usize) {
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
        }
    }

    /// What the user said is kept in full. The oldest replies shrink to a line per action.
    fn fold_old_exchanges(&mut self) {
        let replies = self.turns.iter().filter(|t| matches!(t, Turn::Assistant { .. })).count();
        if replies <= MAX_EXCHANGES {
            return;
        }
        let mut folding = replies - KEEP_EXCHANGES;
        let mut inside = false;
        for turn in std::mem::take(&mut self.turns) {
            match turn {
                Turn::Assistant { calls, .. } if folding > 0 => {
                    folding -= 1;
                    inside = true;
                    self.log.extend(calls.iter().map(|call| {
                        let why = call.arguments.get("why").and_then(Value::as_str).unwrap_or_default();
                        format!("- {} {why}", call.name).trim_end().to_string()
                    }));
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use freesky_api::EncodedImage;
    use serde_json::json;

    fn picture() -> Part {
        Part::Image(EncodedImage { mime: "image/jpeg", width: 1, height: 1, data: vec![1].into() })
    }

    fn step(history: &mut History, n: usize) {
        let call = ToolCall { id: n.to_string(), name: "click".into(), arguments: json!({"why": format!("step {n}")}) };
        let result = ToolResult { call_id: n.to_string(), name: "click".into(), text: "Done.".into(), is_error: false };
        history.exchange(String::new(), vec![call], None, vec![result]);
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
            let turns = history.request(&[]);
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
}
