//! What an answer consists of. No widgets here. The Mac application reads answers the same way, see
//! `DesktopText.swift`.

/// The little Markdown that models write.
#[derive(Debug, PartialEq)]
pub enum Block<'a> {
    /// A few words that are the whole answer: a time, a price, a name.
    Fact(&'a str),
    Title(&'a str),
    /// The number is empty for a mere point.
    Point(&'a str, &'a str),
    Text(&'a str),
    /// The first row names the columns.
    Table(Vec<Vec<&'a str>>),
    /// To be used as it is.
    Code(String),
    /// Beside the matter, such as where it is from.
    Aside(&'a str),
}

/// A longer one is a sentence to read, and no longer something to see at a glance.
const FACT: usize = 60;

pub fn blocks(text: &str) -> Vec<Block<'_>> {
    let mut found = Vec::new();
    let mut rest = text.lines().map(str::trim_end);
    while let Some(whole) = rest.next() {
        let line = whole.trim_start();
        let next = rest.clone().map(str::trim_start).find(|line| !line.is_empty()).unwrap_or_default();
        let bare = line.trim_start_matches('#').trim_start();
        found.push(if line.is_empty() {
            continue;
        } else if line.starts_with("```") {
            let code: Vec<&str> = rest.by_ref().take_while(|line| !line.trim_start().starts_with("```")).collect();
            if code.is_empty() {
                continue;
            }
            Block::Code(code.join("\n"))
        } else if let Some(first) = cells(line) {
            let mut rows = vec![first];
            while let Some(row) = rest.clone().next().and_then(|line| cells(line.trim_start())) {
                rest.next();
                rows.push(row);
            }
            // The line below the names says only that they are names.
            rows.retain(|row| !row.iter().all(|cell| cell.contains("--") && cell.chars().all(|c| ":- ".contains(c))));
            let columns = rows.iter().map(Vec::len).max().unwrap_or_default();
            rows.iter_mut().for_each(|row| row.resize(columns, ""));
            if rows.is_empty() { Block::Text(line) } else { Block::Table(rows) }
        } else if let Some((number, text)) = point(line) {
            Block::Point(number, text)
        } else if bare.len() < line.len() && !bare.is_empty() {
            Block::Title(bare)
        } else if let Some(aside) = aside(line) {
            Block::Aside(aside)
        } else if found.is_empty() && line.chars().count() <= 120 && (point(next).is_some() || cells(next).is_some()) {
            // "The news of today:" is what the list below is called.
            Block::Title(line.trim_end_matches(':'))
        } else {
            Block::Text(line)
        });
    }
    if let [Block::Text(text)] = found[..]
        && text.chars().count() <= FACT
    {
        return vec![Block::Fact(text)];
    }
    found
}

/// What goes to the clipboard: of a command only the command, without the marks around it.
pub fn to_copy(text: &str) -> String {
    match &blocks(text)[..] {
        [Block::Code(code)] => code.clone(),
        _ => text.into(),
    }
}

fn point(line: &str) -> Option<(&str, &str)> {
    if let Some(text) = ["- ", "• ", "* "].iter().find_map(|mark| line.strip_prefix(mark)) {
        return Some(("", text.trim_start()));
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let text = [". ", ") "].iter().find_map(|mark| line[digits..].strip_prefix(mark))?;
    (1..=2).contains(&digits).then(|| (&line[..digits], text.trim_start()))
}

fn cells(line: &str) -> Option<Vec<&str>> {
    let row = line.strip_prefix('|')?;
    let row = row.strip_suffix('|').unwrap_or(row);
    Some(row.split('|').map(str::trim).collect())
}

/// A line that is in italics as a whole.
fn aside(line: &str) -> Option<&str> {
    let inside = |mark: char| line.strip_prefix(mark)?.strip_suffix(mark).filter(|text| !text.contains(mark));
    ['_', '*'].into_iter().find_map(inside).filter(|text| !text.is_empty())
}

/// How wide the columns of a table become that has this much room. Those that need little get it, and
/// the others share what is left.
pub fn shares(needs: &[f64], room: f64) -> Vec<f64> {
    if needs.iter().sum::<f64>() <= room {
        return needs.to_vec();
    }
    let mut order: Vec<usize> = (0..needs.len()).collect();
    order.sort_by(|a, b| needs[*a].total_cmp(&needs[*b]));
    let (mut shares, mut left) = (vec![0.0; needs.len()], room);
    for (n, column) in order.into_iter().enumerate() {
        shares[column] = needs[column].min(left / (needs.len() - n) as f64);
        left -= shares[column];
    }
    shares
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_has_a_title_and_points() {
        assert_eq!(
            blocks("Today:\n\n- **One**: a\n\n• Two\n12) Three\n\nThat is all.\n_Source: x_"),
            [
                Block::Title("Today"),
                Block::Point("", "**One**: a"),
                Block::Point("", "Two"),
                Block::Point("12", "Three"),
                Block::Text("That is all."),
                Block::Aside("Source: x")
            ]
        );
        assert_eq!(blocks("## News\n1.5 million"), [Block::Title("News"), Block::Text("1.5 million")]);
    }

    #[test]
    fn what_is_no_list_does_not_become_one() {
        assert_eq!(blocks("It is **12:40**."), [Block::Fact("It is **12:40**.")]);
        assert_eq!(blocks("-5 °C"), [Block::Fact("-5 °C")]);
        assert_eq!(blocks("It is 12.\nReally."), [Block::Text("It is 12."), Block::Text("Really.")]);
        let sentence = "It is late because the train before it has stopped at a red signal.";
        assert_eq!(blocks(sentence), [Block::Text(sentence)]);
        assert_eq!(blocks("**Yes**"), [Block::Fact("**Yes**")]);
        assert_eq!(blocks("#"), [Block::Fact("#")]);
        assert_eq!(blocks(""), []);
    }

    #[test]
    fn tables_and_code_are_read() {
        assert_eq!(
            blocks("The two plans:\n| Plan | Price |\n|:---|---:|\n| Free | 0 € |\n| Team |\n| Pro | - |\nDone."),
            [
                Block::Title("The two plans"),
                Block::Table(vec![vec!["Plan", "Price"], vec!["Free", "0 €"], vec!["Team", ""], vec!["Pro", "-"]]),
                Block::Text("Done.")
            ]
        );
        assert_eq!(
            blocks("Run this:\n```sh\nif a; then\n  # b\n\n- c\n```"),
            [Block::Text("Run this:"), Block::Code("if a; then\n  # b\n\n- c".into())]
        );
        assert_eq!(blocks("```\n```"), []);
        assert_eq!(blocks("|---|---|"), [Block::Fact("|---|---|")], "Not a table without anything in it");
        assert_eq!([to_copy("```\nls\n```"), to_copy("Run\n```\nls\n```")], ["ls", "Run\n```\nls\n```"]);
    }

    #[test]
    fn columns_that_need_little_get_it() {
        assert_eq!(shares(&[100.0, 200.0], 400.0), [100.0, 200.0]);
        assert_eq!(shares(&[900.0, 100.0, 700.0], 700.0), [300.0, 100.0, 300.0]);
    }
}
