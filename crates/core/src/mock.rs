//! A stand-in for a real model, for trying the app without an API key. It understands
//! "open <app>" and "open <app> and type <text>", and nothing else.

use crate::{action::*, ports::*};
use async_trait::async_trait;

pub struct PracticeModel;

fn parse(goal: &str) -> Option<(String, Option<String>)> {
    let goal = goal.trim().trim_end_matches('.');
    let rest = goal.get(..5).filter(|p| p.eq_ignore_ascii_case("open "))?.len();
    let rest = &goal[rest..];
    match rest.to_ascii_lowercase().find(" and type ") {
        Some(i) => Some((rest[..i].trim().into(), Some(rest[i + 10..].into()))),
        None => Some((rest.trim().into(), None)),
    }
}

#[async_trait]
impl Model for PracticeModel {
    async fn next(&self, r: ModelRequest<'_>) -> Result<ModelReply, ModelError> {
        // The newest correction replaces the goal.
        let goal = r.corrections.last().map_or(r.goal, |c| c.as_str());
        let done = |prefix: &str| r.history.iter().any(|h| h.starts_with(prefix) && !h.ends_with("nothing visible changed"));
        let action = match parse(goal) {
            None => Action::GiveUp {
                reason: "Practice mode only understands \"open <app>\" and \"open <app> and type <text>\". Add an API key in Settings for anything else.".into(),
            },
            Some((app, _)) if !done(&format!("Open {app}.")) => Action::OpenApp { name: app },
            // Notepad reopens old notes, so start a new one instead of typing into them.
            Some((app, Some(_))) if app.eq_ignore_ascii_case("notepad") && !done("Press Ctrl+N") => {
                Action::PressKeys { keys: vec!["ctrl".into(), "n".into()] }
            }
            Some((_, Some(text))) if !done("Type ") => Action::TypeText { text },
            Some((app, text)) => Action::Complete {
                summary: match text {
                    Some(_) => format!("Opened {app} and typed your text."),
                    None => format!("Opened {app}."),
                },
            },
        };
        Ok(ModelReply {
            proposal: Proposal {
                action,
                expected_result: "the screen changes".into(),
                sensitive: false,
                frame_id: r.observation.frame_id,
                revision: r.revision,
            },
            usage: Usage::default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn understands_its_two_phrases() {
        assert_eq!(parse("Open Notepad and type Hello World"), Some(("Notepad".into(), Some("Hello World".into()))));
        assert_eq!(parse("open calculator."), Some(("calculator".into(), None)));
        assert_eq!(parse("book a flight"), None);
        assert_eq!(parse("öpen"), None);
    }
}
