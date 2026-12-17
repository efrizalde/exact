use exact_data_seam::{DataError, DataSource, Value};

const MULTIPLIER: u32 = 1664525;
#[rustfmt::skip]
const WORDS: [&str; 67] = [
    "fold", "hinge", "panel", "segment", "posture", "viewport", "inset", "band", "margin", "layout", "continuous", "folded",
    "open", "book", "half", "closed", "cover", "inner", "display", "scale", "raster", "text", "cache", "reflow", "column", "pane",
    "list", "detail", "sheet", "keyboard", "route", "push", "back", "tab", "scroll", "offset", "frame", "commit", "settle", "clock",
    "web", "kernel", "runner", "host", "agent", "plan", "bake", "contract", "style", "length", "width", "height", "left", "right",
    "top", "bottom", "row", "gap", "padding", "border", "radius", "shadow", "image", "caption", "feed", "note", "draft",
];
#[rustfmt::skip]
const TITLES: [&str; 24] = [
    "The division region", "Two postures, no more", "Segments count from the left", "The band belongs to nobody",
    "A closed Duo is continuous", "Width is the only cover fact", "Occlusions are insets", "The hinge relayouts",
    "One ABI entry", "The web resolves env() itself", "Chromium is the oracle", "prefer segments 2x1",
    "Index past the grid", "No fallback argument", "The bake answers continuous", "A fold mid-reading",
    "Keyboard across a fold", "Sheet across a fold", "Push across a fold", "Scroll across a fold",
    "Both sessions follow", "Rotation is not here", "Split View is not here", "The margins are UIKit's",
];
const HANDLES: [&str; 10] = [
    "ada", "bram", "cleo", "dev", "esme", "finn", "greta", "hollis", "ines", "jude",
];

#[cfg(not(test))]
struct DuoData;

#[cfg(test)]
use tests::DuoData;

#[cfg(not(test))]
impl DuoData {
    fn rng(&self, state: u32) -> Lcg<MULTIPLIER> {
        Lcg { state }
    }

    fn size(&self, full: usize) -> usize {
        full
    }
}

impl DataSource for DuoData {
    fn query(&mut self, source: &str, args: &[Value]) -> Result<Value, DataError> {
        match source {
            "arrangementSupport" => answer(args, &[&["available"]], || {
                Value::record(vec![Value::Bool(false)])
            }),
            "items" => answer(args, &[&["id", "title", "summary", "body"]], || {
                items(&mut self.rng(1076), &TITLES[..self.size(TITLES.len())])
            }),
            // The four pictures named by the image rows are outside the corpus.
            "imageRows" => answer(args, &[&["id", "asset", "caption"]], || Value::list(vec![])),
            "document" => answer(args, &[&["blocks"], &["id", "text"]], || {
                document(&mut self.rng(951), self.size(14))
            }),
            "feed" => answer(args, &[&["id", "who", "body"]], || {
                let rows = self.size(200);
                #[cfg(test)]
                self.seed_feed(rows);
                feed(&mut self.rng(669), rows)
            }),
            "keyboardRows" => answer(args, &[&["id"]], || keyboard_rows(self.size(40))),
            other => Err(DataError::UnknownSource(other.into())),
        }
    }
}

type Answer = Result<Value, DataError>;

fn answer(args: &[Value], orders: &[&[&str]], get: impl FnOnce() -> Value) -> Answer {
    if !args.is_empty() {
        return Err(DataError::BadArguments("expected no arguments".into()));
    }
    let orders = orders
        .iter()
        .map(|fields| Value::list(fields.iter().copied().map(Value::str).collect()))
        .collect();
    Ok(Value::record(vec![Value::list(orders), get()]))
}

struct Lcg<const FACTOR: u32> {
    state: u32,
    #[cfg(test)]
    draws: std::rc::Rc<std::cell::Cell<usize>>,
}

impl<const FACTOR: u32> Lcg<FACTOR> {
    fn index(&mut self, upper: usize) -> usize {
        self.state = self.state.wrapping_mul(FACTOR).wrapping_add(1013904223);
        #[cfg(test)]
        self.draws.set(self.draws.get() + 1);
        // The high 32 bits give floor((state / 2^32) * upper).
        ((u64::from(self.state) * upper as u64) >> 32) as usize
    }

    fn sentence(&mut self, words: usize) -> String {
        let mut text = String::with_capacity(words * 12);
        self.append_sentence(&mut text, words);
        text
    }

    fn append_sentence(&mut self, text: &mut String, words: usize) {
        let start = text.len();
        text.push_str(WORDS[self.index(WORDS.len())]);
        text[start..start + 1].make_ascii_uppercase();
        for _ in 1..words {
            text.push(' ');
            text.push_str(WORDS[self.index(WORDS.len())]);
        }
        text.push('.');
    }

    fn paragraph(&mut self, sentences: usize) -> String {
        let mut text = String::with_capacity(sentences * 128);
        for i in 0..sentences {
            if i > 0 {
                text.push(' ');
            }
            let words = 8 + self.index(10);
            self.append_sentence(&mut text, words);
        }
        text
    }
}

fn items<const FACTOR: u32>(next: &mut Lcg<FACTOR>, titles: &[&str]) -> Value {
    let mut rows = Vec::with_capacity(titles.len());
    for (i, title) in titles.iter().enumerate() {
        let words = 6 + next.index(6);
        let summary = Value::from(next.sentence(words));
        let body = [4, 5, 3].map(|count| Value::from(next.paragraph(count)));
        rows.push(Value::record(vec![
            Value::Number((i + 1) as f64),
            Value::str(title),
            summary,
            Value::list(body.into()),
        ]));
    }
    Value::list(rows)
}

fn document(next: &mut Lcg<MULTIPLIER>, sections: usize) -> Value {
    let mut blocks = vec![String::from(
        "A long document for the text caches: headings, paragraphs, lists and code, laid out at 951 points and again at 466.",
    )];
    for section in 1..=sections {
        let heading = next.sentence(3);
        blocks.push(format!("## {section}. {}", heading.trim_end_matches('.')));
        for _ in 0..4 {
            let sentences = 5 + next.index(4);
            blocks.push(next.paragraph(sentences));
        }
        let heading = next.sentence(2);
        blocks.push(format!("### {}", heading.trim_end_matches('.')));
        blocks.push(
            (0..5)
                .map(|_| {
                    let words = 6 + next.index(8);
                    format!("- {}", next.sentence(words))
                })
                .collect::<Vec<_>>()
                .join("\n"),
        );
        blocks.push(format!(
            "```\nfn segment(x: u8, y: u8) -> Rect {{ grid[y * cols + x] }} // {section}\nlet posture = if any_division_active {{ \"folded\" }} else {{ \"continuous\" }};\n```"
        ));
        for _ in 0..2 {
            let sentences = 4 + next.index(4);
            blocks.push(next.paragraph(sentences));
        }
        blocks.push(format!("> {}", next.sentence(12)));
    }
    let rows = blocks
        .into_iter()
        .enumerate()
        .map(|(id, text)| Value::record(vec![Value::Number(id as f64), Value::from(text)]))
        .collect();
    Value::record(vec![Value::list(rows)])
}

fn feed(next: &mut Lcg<MULTIPLIER>, rows: usize) -> Value {
    let rows = (0..rows).map(|i| {
        let sentences = 1 + next.index(3);
        Value::record(vec![
            Value::Number((i + 1) as f64),
            Value::str(HANDLES[i % HANDLES.len()]),
            Value::from(next.paragraph(sentences)),
        ])
    });
    Value::list(rows.collect())
}

fn keyboard_rows(rows: usize) -> Value {
    let rows = (0..rows).map(|id| Value::record(vec![Value::Number(id as f64)]));
    Value::list(rows.collect())
}

exact_logic_abi::export!(DuoData, DuoData, stateless);

#[cfg(test)]
mod tests;
