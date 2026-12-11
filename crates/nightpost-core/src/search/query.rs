//! The query tree and the parser that builds it from what was typed.
//!
//! Grammar, loosest first (as Gmail reads it, `OR` binds tighter than the
//! space between words, so `a b OR c` is `a AND (b OR c)`):
//!
//! ```text
//! query   := item*                      all must match; a bare AND is ignored
//! item    := unary (OR unary)*
//! unary   := '-'* primary               each '-' negates
//! primary := '(' query ')'              a group
//!          | '{' query '}'              any of these (Gmail's braces)
//!          | '"' text '"'               an exact phrase
//!          | operator ':' value         from:anna, from:"Anna Smith", subject:(a b)
//!          | word                       matches from the word's start
//! ```
//!
//! Anything that doesn't fit is read as plain words, so parsing never fails.

use super::{values, MAX_CHARS, MAX_DEPTH, MAX_TERMS};
use chrono::{DateTime, Local, Utc};

/// Which part of a message some words must be in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    /// `from:` the sender's name or address.
    From,
    /// `to:` the To and Cc names and addresses (as Gmail's `to:` does).
    To,
    /// `cc:` the Cc names and addresses. The local index keeps To and Cc
    /// together, so locally it's the same as `to:`.
    Cc,
    /// `subject:`
    Subject,
    /// `filename:` attachment names (`filename:pdf`).
    Filename,
}

/// A message flag asked for with `is:`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flag {
    Unread,
    Read,
    Starred,
    Unstarred,
    /// NightPost's own pins; the server knows nothing about them.
    Pinned,
}

/// One condition in a query.
#[derive(Debug, Clone, PartialEq)]
pub enum Term {
    /// Words to look up, in `field` or anywhere. A `phrase` ("…") must
    /// appear as written; otherwise each word matches from its start, so
    /// "inv" finds "invoice". The text always has a letter or digit in it.
    Words { field: Option<Field>, text: String, phrase: bool },
    /// `is:unread` and the like.
    Is(Flag),
    /// `has:attachment`.
    HasAttachment,
    /// `in:` a folder by its role (`inbox`, `sent`, `drafts`, `trash`,
    /// `spam`, `starred`, `archive`, `all`), `anywhere` (Trash and Spam
    /// included), or else a folder or label by name. As typed.
    In(String),
    /// `label:` a folder or Gmail label by name, as typed.
    Label(String),
    /// `category:` an inbox tab, by name or number, as typed.
    Category(String),
    /// Sent before this moment: `before:`, `older:`, `older_than:`.
    Before(DateTime<Utc>),
    /// Sent at or after this moment: `after:`, `newer:`, `newer_than:`.
    After(DateTime<Utc>),
    /// Bigger than this many bytes: `larger:`, `size:`.
    Larger(u64),
    /// Smaller than this many bytes: `smaller:`.
    Smaller(u64),
}

/// A query tree.
#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    /// Every child matches.
    And(Vec<Node>),
    /// At least one child matches.
    Or(Vec<Node>),
    /// The child doesn't match.
    Not(Box<Node>),
    /// One condition.
    Term(Term),
}

impl Node {
    /// Whether this node or any below it satisfies `test`.
    pub fn any_term(&self, test: &dyn Fn(&Term) -> bool) -> bool {
        match self {
            Node::And(c) | Node::Or(c) => c.iter().any(|n| n.any_term(test)),
            Node::Not(n) => n.any_term(test),
            Node::Term(t) => test(t),
        }
    }
}

/// A parsed search. `root` is `None` for a query with nothing to search
/// for (empty, or only punctuation), which matches everything.
#[derive(Debug, Clone, PartialEq)]
pub struct Query {
    pub root: Option<Node>,
}

impl Query {
    /// Read a search as typed. Dates such as `after:monday` count back
    /// from now, in local time. Never fails; see the module notes.
    pub fn parse(input: &str) -> Query {
        Query::parse_at(input, Local::now())
    }

    /// [`Query::parse`], with "now" given, for tests.
    pub fn parse_at(input: &str, now: DateTime<Local>) -> Query {
        // Cut by characters, never mid-character.
        let chars: Vec<char> = input.chars().take(MAX_CHARS).collect();
        let mut p = Parser { s: chars, pos: 0, depth: 0, terms: 0, now };
        Query { root: p.items(None) }
    }

    /// Whether the query asks for Trash or Spam (`in:trash`, `in:spam`,
    /// `in:anywhere`), which a search otherwise leaves out.
    pub fn wants_bin(&self) -> bool {
        self.root.as_ref().is_some_and(|n| {
            n.any_term(&|t| matches!(t, Term::In(f) if ["trash", "bin", "spam", "junk", "anywhere"].contains(&f.to_lowercase().as_str())))
        })
    }

    /// Whether the query has any words to look up (and so results can be
    /// ranked by how well they match).
    pub fn has_words(&self) -> bool {
        self.root.as_ref().is_some_and(|n| n.any_term(&|t| matches!(t, Term::Words { .. })))
    }
}

struct Parser {
    s: Vec<char>,
    pos: usize,
    depth: usize,
    terms: usize,
    now: DateTime<Local>,
}

/// Operators whose value is words in a field.
fn field_of(op: &str) -> Option<Field> {
    Some(match op {
        "from" => Field::From,
        "to" => Field::To,
        "cc" => Field::Cc,
        "subject" => Field::Subject,
        "filename" => Field::Filename,
        _ => return None,
    })
}

const OPERATORS: &[&str] = &[
    "from", "to", "cc", "subject", "filename", "is", "has", "in", "label", "category", "before", "after", "older", "newer",
    "older_than", "newer_than", "larger", "smaller", "size",
];

impl Parser {
    fn peek(&self) -> Option<char> {
        self.s.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.pos += 1;
        }
    }

    /// Consume `kw` (case-sensitive, as Gmail's `OR` is) if it's a whole
    /// word here.
    fn keyword(&mut self, kw: &str) -> bool {
        let n = kw.chars().count();
        let here = self.s.get(self.pos..self.pos + n).is_some_and(|w| w.iter().copied().eq(kw.chars()));
        let ends = self.s.get(self.pos + n).is_none_or(|c| c.is_whitespace() || "(){}\"-".contains(*c));
        if here && ends {
            self.pos += n;
        }
        here && ends
    }

    /// Items until `close` (consumed) or the end, all of which must match.
    fn items(&mut self, close: Option<char>) -> Option<Node> {
        let mut all = Vec::new();
        loop {
            self.skip_ws();
            match self.peek() {
                None => break,
                Some(c) if Some(c) == close => {
                    self.pos += 1;
                    break;
                }
                // A closing bracket with nothing open: ignore it.
                Some(')' | '}') => {
                    self.pos += 1;
                    continue;
                }
                _ => {}
            }
            if self.keyword("AND") {
                continue;
            }
            let before = self.pos;
            all.extend(self.item());
            // Every turn must move on, or a bug here would hang the UI.
            if self.pos == before {
                self.pos += 1;
            }
        }
        join(all, Node::And)
    }

    /// One item: `unary (OR unary)*`.
    fn item(&mut self) -> Option<Node> {
        let mut any: Vec<Node> = self.unary().into_iter().collect();
        loop {
            let back = self.pos;
            self.skip_ws();
            if !self.keyword("OR") {
                self.pos = back;
                break;
            }
            any.extend(self.unary());
        }
        join(any, Node::Or)
    }

    fn unary(&mut self) -> Option<Node> {
        self.skip_ws();
        // A loop, not recursion, so "-----…" can't run the stack out.
        let mut negate = false;
        while self.peek() == Some('-') && self.s.get(self.pos + 1).is_some_and(|c| !c.is_whitespace()) {
            negate = !negate;
            self.pos += 1;
        }
        let node = self.primary()?;
        Some(if negate { Node::Not(Box::new(node)) } else { node })
    }

    fn primary(&mut self) -> Option<Node> {
        self.skip_ws();
        match self.peek()? {
            // Closing brackets belong to `items`.
            ')' | '}' => None,
            open @ ('(' | '{') => self.group(open),
            '"' => {
                let text = self.quoted();
                self.words(None, text, true)
            }
            _ => {
                let word = self.bare();
                self.word_or_operator(word)
            }
        }
    }

    /// A bracketed group; `{ }` means any of its items.
    fn group(&mut self, open: char) -> Option<Node> {
        self.pos += 1;
        if self.depth >= MAX_DEPTH {
            // Too deep: read on as if the bracket weren't there.
            return None;
        }
        self.depth += 1;
        let inner = self.items(Some(if open == '{' { '}' } else { ')' }));
        self.depth -= 1;
        match inner {
            Some(Node::And(all)) if open == '{' => Some(Node::Or(all)),
            other => other,
        }
    }

    /// Text up to the closing quote (or the end), the quotes consumed.
    fn quoted(&mut self) -> String {
        self.pos += 1;
        let start = self.pos;
        while self.peek().is_some_and(|c| c != '"') {
            self.pos += 1;
        }
        let text: String = self.s[start..self.pos].iter().collect();
        if self.peek() == Some('"') {
            self.pos += 1;
        }
        text
    }

    /// A word: up to a space or bracket. A quote straight after `op:`
    /// ends it too, so `from:"Anna Smith"` reads its value next.
    fn bare(&mut self) -> String {
        let mut word = String::new();
        while let Some(c) = self.peek() {
            if c.is_whitespace() || "(){}".contains(c) || (c == '"' && word.ends_with(':')) {
                break;
            }
            word.push(c);
            self.pos += 1;
        }
        word
    }

    fn word_or_operator(&mut self, word: String) -> Option<Node> {
        let Some((op, value)) = word.split_once(':') else {
            return self.words(None, word, false);
        };
        let op = op.to_lowercase();
        if !OPERATORS.contains(&op.as_str()) {
            return self.words(None, word, false);
        }
        let mut value = value.to_string();
        let mut quoted = false;
        if value.is_empty() {
            match self.peek() {
                Some('"') => {
                    value = self.quoted();
                    quoted = true;
                }
                // subject:(a b): the words in the group are all subject words.
                Some('(') if field_of(&op).is_some() => {
                    let field = field_of(&op)?;
                    return self.group('(').map(|n| with_field(n, field));
                }
                _ => {}
            }
        }
        if value.trim().is_empty() {
            // "from:" while it's still being typed: nothing to search yet.
            return None;
        }
        if let Some(field) = field_of(&op) {
            return self.words(Some(field), value, quoted);
        }
        match self.operator(&op, value.trim()) {
            Some(term) => self.leaf(term),
            // `before:soon`: not a date, so search the words.
            None => self.words(None, format!("{op}:{value}"), false),
        }
    }

    /// The term for a non-field operator, or `None` if the value makes no
    /// sense for it.
    fn operator(&self, op: &str, value: &str) -> Option<Term> {
        let lower = value.to_lowercase();
        Some(match op {
            "is" => Term::Is(match lower.as_str() {
                "unread" => Flag::Unread,
                "read" => Flag::Read,
                "starred" => Flag::Starred,
                "unstarred" => Flag::Unstarred,
                "pinned" => Flag::Pinned,
                _ => return None,
            }),
            "has" => match lower.as_str() {
                "attachment" | "attachments" => Term::HasAttachment,
                _ => return None,
            },
            "in" => Term::In(value.to_string()),
            "label" => Term::Label(value.to_string()),
            "category" => Term::Category(value.to_string()),
            "before" | "older" => Term::Before(values::moment(value, self.now)?),
            "after" | "newer" => Term::After(values::moment(value, self.now)?),
            "older_than" => Term::Before(values::ago(value, self.now)?),
            "newer_than" => Term::After(values::ago(value, self.now)?),
            "larger" | "size" => Term::Larger(values::size(value)?),
            "smaller" => Term::Smaller(values::size(value)?),
            _ => return None,
        })
    }

    /// Words, unless there's nothing in them to search for ("!!!").
    fn words(&mut self, field: Option<Field>, text: String, phrase: bool) -> Option<Node> {
        if !text.chars().any(char::is_alphanumeric) {
            return None;
        }
        self.leaf(Term::Words { field, text, phrase })
    }

    /// A term, unless the query already has [`MAX_TERMS`].
    fn leaf(&mut self, term: Term) -> Option<Node> {
        if self.terms >= MAX_TERMS {
            return None;
        }
        self.terms += 1;
        Some(Node::Term(term))
    }
}

/// `make(nodes)`, or the node alone if there's one, or `None` if none.
fn join(mut nodes: Vec<Node>, make: fn(Vec<Node>) -> Node) -> Option<Node> {
    match nodes.len() {
        0 => None,
        1 => nodes.pop(),
        _ => Some(make(nodes)),
    }
}

/// Put words that have no field of their own into `field`.
fn with_field(node: Node, field: Field) -> Node {
    match node {
        Node::And(c) => Node::And(c.into_iter().map(|n| with_field(n, field)).collect()),
        Node::Or(c) => Node::Or(c.into_iter().map(|n| with_field(n, field)).collect()),
        Node::Not(n) => Node::Not(Box::new(with_field(*n, field))),
        Node::Term(Term::Words { field: None, text, phrase }) => Node::Term(Term::Words { field: Some(field), text, phrase }),
        other => other,
    }
}
