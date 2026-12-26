//! Asks Claude for the next action. Every step is one self-contained request: the instructions, a
//! short text log of what has happened, and only the current screenshot. Old screenshots are never
//! sent again, which keeps each step's cost and delay flat.

mod tools;

use anthropic::{
    ApiErrorKind, CallError, Client,
    types::beta::messages::*,
};
use async_trait::async_trait;
use skydive_core::{
    action::Proposal,
    ports::*,
    prompt::{SAFETY, clip, describe},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effort {
    Low,
    Medium,
    High,
}

pub struct Claude {
    client: Client,
    model: String,
    effort: Effort,
}

const CHOOSING: &str = "\
You operate a Windows computer for the user by choosing one action at a time. Each turn you get the \
user's request, a log of what has happened, the controls Windows reports, and a screenshot of the \
screen as it is now. Reply with exactly one tool call.

Choosing actions
- Prefer element_id from the controls list. Use x and y, in pixels of the screenshot, only for things that are not listed.
- Check the screenshot and the log before moving on. If the last action did not have the expected result, try something different instead of repeating it.
- To open an app, use open_app with its Start menu name.
- Text goes to the focused control. Click a field first if it is not focused.
- Use wait only when something is visibly loading.
- Call complete only when the screenshot shows the request is done, and say plainly what was done. If it cannot be done, call give_up and say why.
- Use ask_user when the request is ambiguous in a way that matters, or when a password, a verification code, a CAPTCHA or payment details are needed. Never type those yourself.
";

impl Claude {
    /// With no key, uses whatever the environment offers: `ANTHROPIC_API_KEY` or an `ant auth login`.
    pub fn new(key: Option<&str>, model: &str, effort: Effort) -> Result<Self, ModelError> {
        let client = match key {
            Some(k) => Client::new(k),
            None => Client::from_env(),
        }
        .map_err(|e| ModelError::Fatal(format!("Claude is not set up: {e}. Add an API key in Settings.")))?;
        Ok(Self::with_client(client, model, effort))
    }

    pub fn with_client(client: Client, model: &str, effort: Effort) -> Self {
        Self { client, model: model.into(), effort }
    }

    fn params(&self, r: &ModelRequest) -> MessageCreateParams {
        let obs = r.observation;
        let content: Vec<BetaContentBlockParam> = vec![
            BetaImageBlockParam::from_bytes(obs.jpeg.as_slice(), BetaBase64ImageSourceMediaType::Jpeg).into(),
            BetaContentBlockParam::text(describe(r, None)),
        ];
        let effort = match self.effort {
            Effort::Low => BetaEffortLevel::Low,
            Effort::Medium => BetaEffortLevel::Medium,
            Effort::High => BetaEffortLevel::High,
        };
        // Tools come before the system prompt, so this one mark caches both.
        let system = BetaTextBlockParam::new(format!("{CHOOSING}\n{SAFETY}")).cache_control(BetaCacheControl::ephemeral());
        let mut p = MessageCreateParams::new(self.model.as_str(), [BetaMessageParam::user(content)], 16000)
            .system([system])
            .tool_choice(BetaToolChoiceAuto::new().disable_parallel_tool_use(true))
            .output_config(BetaOutputConfig::new().effort(effort));
        for t in tools::all() {
            p = p.add_tool(t);
        }
        // If a safety classifier declines, another model may answer. Haiku has no such fallback.
        if !self.model.contains("haiku") {
            p = p.add_beta("server-side-fallback-2026-07-01").fallbacks(BetaFallbacksParam::Default);
        }
        p
    }
}

fn explain(e: CallError) -> ModelError {
    match e {
        CallError::Api(e) => match e.kind() {
            ApiErrorKind::Authentication => ModelError::Fatal("The API key was not accepted. Check it in Settings.".into()),
            ApiErrorKind::PermissionDenied | ApiErrorKind::NotFound => {
                ModelError::Fatal(format!("This account cannot use the selected model: {e}"))
            }
            ApiErrorKind::RateLimit => ModelError::Fatal("The account's rate limit was reached. Wait a minute, then continue.".into()),
            _ if e.is_server_error() => ModelError::BadReply(format!("the service had a problem ({e})")),
            _ => ModelError::Fatal(format!("Claude rejected the request: {e}")),
        },
        CallError::Timeout(_) => ModelError::BadReply("the request timed out".into()),
        CallError::Connection(e) => ModelError::Fatal(format!("Could not reach Claude. Check the internet connection. ({e})")),
        e => ModelError::Fatal(format!("The request failed: {e}")),
    }
}

#[async_trait]
impl Model for Claude {
    async fn next(&self, r: ModelRequest<'_>) -> Result<ModelReply, ModelError> {
        let reply = self.client.beta().messages().create(self.params(&r)).await.map_err(explain)?;
        let u = &reply.usage;
        let usage = Usage {
            input_tokens: (u.input_tokens + u.cache_creation_input_tokens.unwrap_or(0) + u.cache_read_input_tokens.unwrap_or(0)) as u64,
            output_tokens: u.output_tokens as u64,
        };
        match &reply.stop_reason {
            Some(BetaStopReason::ToolUse) => {}
            Some(BetaStopReason::Refusal) => return Err(ModelError::Fatal("Claude declined this request.".into())),
            Some(BetaStopReason::MaxTokens) => return Err(ModelError::BadReply("it was cut off".into())),
            // Any other ending may hold an incomplete call, so nothing in it is used.
            _ => {
                let text = clip(&reply.text(), 200);
                return Err(ModelError::BadReply(format!("it had no tool call. Reply with exactly one tool call. You said: {text}")));
            }
        }
        // Calls before a fallback mark came from the model that declined.
        let start = reply.content.iter().rposition(|b| b.kind() == "fallback").map_or(0, |i| i + 1);
        let mut calls = reply.content[start..].iter().filter_map(|b| match b {
            BetaContentBlock::ToolUse(t) => Some(t),
            _ => None,
        });
        let (Some(call), None) = (calls.next(), calls.next()) else {
            return Err(ModelError::BadReply("reply with exactly one tool call".into()));
        };
        let d = tools::decode(call).map_err(ModelError::BadReply)?;
        Ok(ModelReply {
            proposal: Proposal {
                action: d.action,
                expected_result: d.expected,
                sensitive: d.sensitive,
                frame_id: r.observation.frame_id,
                revision: r.revision,
            },
            usage,
        })
    }
}
