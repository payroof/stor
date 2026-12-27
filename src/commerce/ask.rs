//! Questions to the buyer: what a product asks before it goes in the bag (a name for a
//! ticket, a link to review, a size). The Products tab's `Ask` cell lists them, the bag line
//! keeps the answers, and the order seals them for the merchant (and, later, for the
//! events it sends).
use crate::{App, stores::StoreId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Most questions one product asks.
pub const MAX_QUESTIONS: usize = 5;
/// Longest question, in characters, not counting the `(optional)` mark.
pub const QUESTION_MAX: usize = 100;
/// Longest answer, in characters.
pub const ANSWER_MAX: usize = 1000;
/// A question ending so (after a space) is optional, and is shown without it.
const OPTIONAL: &str = "(optional)";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub text: String,
    pub required: bool,
}

/// An `Ask` cell: one question per line, at most [`MAX_QUESTIONS`], each at most
/// [`QUESTION_MAX`] characters. A line ending in ` (optional)` is optional.
pub fn parse(cell: &str) -> anyhow::Result<Vec<Question>> {
    let mut questions = Vec::new();
    for line in cell.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let split = line.len().checked_sub(OPTIONAL.len()).filter(|at| {
            line.is_char_boundary(*at)
                    && line[*at..].eq_ignore_ascii_case(OPTIONAL)
                    // The mark is a word of its own; a line of only the mark is caught below.
                    && (*at == 0 || line[..*at].ends_with(char::is_whitespace))
        });
        let text = split.map_or(line, |at| line[..at].trim_end());
        anyhow::ensure!(!text.is_empty(), "a question can't be empty");
        anyhow::ensure!(
            text.chars().count() <= QUESTION_MAX,
            "a question is longer than {QUESTION_MAX} characters"
        );
        questions.push(Question {
            text: text.into(),
            required: split.is_none(),
        });
    }
    anyhow::ensure!(
        questions.len() <= MAX_QUESTIONS,
        "Ask has more than {MAX_QUESTIONS} questions"
    );
    Ok(questions)
}

/// What the answers to a question set are bound to: a different set makes them void.
pub fn fingerprint(questions: &[Question]) -> Vec<u8> {
    crate::crypto::hash(&serde_json::to_string(questions).unwrap_or_default())
}

/// Why answers can't be taken.
#[derive(Debug, PartialEq, Eq)]
pub enum Fault {
    /// Not one answer per question, too long, or not plain text.
    Malformed,
    /// A required question has no answer.
    Missing,
}

/// The answers (one per question, in order) as they will be kept: trimmed. An optional
/// question may be left empty.
pub fn check(questions: &[Question], answers: &[String]) -> Result<Vec<String>, Fault> {
    if answers.len() != questions.len() {
        return Err(Fault::Malformed);
    }
    let mut kept = Vec::with_capacity(answers.len());
    for answer in answers {
        let answer = answer.trim();
        // Plain text: line breaks and tabs, nothing else that doesn't print.
        if answer.chars().count() > ANSWER_MAX
            || answer
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
        {
            return Err(Fault::Malformed);
        }
        kept.push(answer.to_string());
    }
    if questions
        .iter()
        .zip(&kept)
        .any(|(q, a)| q.required && a.is_empty())
    {
        return Err(Fault::Missing);
    }
    Ok(kept)
}

/// Where a bag line's answers are sealed.
pub fn line_purpose(store: &StoreId, customer: &[u8], sku: &str) -> String {
    format!(
        "stortop:v1:{}:cart:{}:{sku}:answers",
        store.0,
        hex::encode(customer)
    )
}
/// Where an order's answers are sealed.
fn order_purpose(store: &StoreId, order: &str) -> String {
    format!("stortop:v1:{}:order:{order}:answers", store.0)
}

/// One answered question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    pub question: String,
    pub answer: String,
}

/// What an order sealed: each product line's questions with their answers, by SKU. An
/// optional question left empty is there with an empty answer.
pub type Answers = BTreeMap<String, Vec<Answer>>;

pub fn seal_order(
    app: &App,
    store: &StoreId,
    order: &str,
    answers: &Answers,
) -> anyhow::Result<String> {
    crate::crypto::seal(
        &app.master,
        order_purpose(store, order).as_bytes(),
        &serde_json::to_vec(answers)?,
    )
}

/// An order's answers, by SKU. Empty when no line asked anything. This is what the
/// order's view, its Orders rows and the events it sends are made from.
pub async fn of_order(app: &App, store: &StoreId, order: &str) -> anyhow::Result<Answers> {
    let sealed: Option<String> =
        sqlx::query_scalar("SELECT answers_ciphertext FROM orders WHERE store_id=? AND id=?")
            .bind(&store.0)
            .bind(order)
            .fetch_one(&app.db)
            .await?;
    let Some(sealed) = sealed else {
        return Ok(Answers::new());
    };
    let plain = crate::crypto::open(&app.master, order_purpose(store, order).as_bytes(), &sealed)?;
    Ok(serde_json::from_slice(&plain)?)
}

/// A line's answers as Orders keeps them: `Question: answer`, a line each, only for the
/// questions that were answered.
pub fn lines(answers: &[Answer]) -> String {
    answers
        .iter()
        .filter(|a| !a.answer.is_empty())
        .map(|a| format!("{}: {}", a.question, a.answer))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    fn q(text: &str, required: bool) -> Question {
        Question {
            text: text.into(),
            required,
        }
    }
    #[test]
    fn an_ask_cell_is_up_to_five_short_questions_some_optional() {
        assert!(parse("").unwrap().is_empty());
        assert_eq!(
            parse("Your name\n  Size (optional) \n\nNote (Optional)").unwrap(),
            [q("Your name", true), q("Size", false), q("Note", false)]
        );
        // A mark alone is no question, and only the end of a line counts.
        assert!(parse(" (optional)").is_err());
        assert_eq!(
            parse("Is it (optional) or not?").unwrap(),
            [q("Is it (optional) or not?", true)]
        );
        assert_eq!(parse("é").unwrap().len(), 1);
        let five = "a\nb\nc\nd\ne";
        assert_eq!(parse(five).unwrap().len(), 5);
        assert!(parse(&format!("{five}\nf")).is_err());
        // The label is counted, not the mark, and in characters.
        let label = "é".repeat(QUESTION_MAX);
        assert!(parse(&label).is_ok());
        assert!(parse(&format!("{label} (optional)")).is_ok());
        assert!(parse(&format!("{label}é")).is_err());
    }
    #[test]
    fn answers_are_checked_against_the_questions() {
        let questions = [q("Name", true), q("Note", false)];
        let mine = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            check(&questions, &mine(&[" Ada ", ""])).unwrap(),
            ["Ada", ""]
        );
        assert_eq!(check(&questions, &mine(&["", "x"])), Err(Fault::Missing));
        assert_eq!(check(&questions, &mine(&["  ", ""])), Err(Fault::Missing));
        assert_eq!(check(&questions, &mine(&["Ada"])), Err(Fault::Malformed));
        assert_eq!(
            check(&questions, &mine(&["Ada", "\u{7}"])),
            Err(Fault::Malformed)
        );
        assert!(check(&questions, &mine(&["a\nb\tc", ""])).is_ok());
        let long = "é".repeat(ANSWER_MAX);
        assert!(check(&questions, &mine(&[&long, ""])).is_ok());
        assert_eq!(
            check(&questions, &mine(&[&format!("{long}é"), ""])),
            Err(Fault::Malformed)
        );
        assert!(check(&[], &[]).unwrap().is_empty());
    }
    #[test]
    fn a_changed_question_set_has_another_fingerprint() {
        let a = [q("Name", true)];
        assert_eq!(fingerprint(&a), fingerprint(&a));
        assert_ne!(fingerprint(&a), fingerprint(&[q("Name", false)]));
        assert_ne!(fingerprint(&a), fingerprint(&[q("Names", true)]));
    }
    #[test]
    fn history_lines_pair_questions_with_answers() {
        let answers = [
            Answer {
                question: "Name".into(),
                answer: "Ada".into(),
            },
            Answer {
                question: "Note".into(),
                answer: String::new(),
            },
            Answer {
                question: "Size".into(),
                answer: "M".into(),
            },
        ];
        assert_eq!(lines(&answers), "Name: Ada\nSize: M");
        assert_eq!(lines(&[]), "");
    }
}
