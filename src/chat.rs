//! Chat domain model and rendering.
//!
//! PubNub ships a purpose-built Chat SDK for JavaScript, Swift, Kotlin, Unity,
//! and Unreal — but not for Rust. The Rust SDK is the core pub/sub client, so
//! the chat layer (message envelope, control events, presence rendering) is
//! modelled here on top of `publish` + `subscribe`.
//!
//! Everything in this module is pure, so the wire format and the rendered
//! output are both testable without a network.

use serde::{Deserialize, Serialize};

/// The `type` set on published messages.
///
/// PubNub echoes this back on subscribe *only on keysets where the message-type
/// feature is enabled* — the shared `demo` keyset does not, so `type` arrives as
/// `None` there. `Event::parse` therefore treats the type as a hint and falls
/// back to discriminating on payload shape.
pub const TYPE_TEXT: &str = "text";
pub const TYPE_TYPING: &str = "typing";

/// A chat message as it travels over the channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub sender: String,
    pub text: String,
}

/// A typing indicator. The Chat SDK sends these as signals; the Rust core SDK
/// has no signal builder, so they ride as typed messages and are filtered out
/// of the transcript by `Event::parse`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypingEvent {
    pub sender: String,
    pub typing: bool,
}

/// A decoded inbound update, ready to render.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Text(ChatMessage),
    Typing(TypingEvent),
    /// A payload we could not decode. Surfaced rather than dropped, because a
    /// shared demo channel carries traffic from every other SDK's samples.
    Unknown(String),
}

impl Event {
    /// Decode a raw subscribe payload.
    ///
    /// `r#type` is only a hint: keysets without the message-type feature (the
    /// public `demo` keyset among them) deliver `None`. The payload shape is
    /// the authority, so both envelopes are tried regardless — the two are
    /// disjoint, since `ChatMessage` requires `text` and `TypingEvent` requires
    /// `typing`.
    pub fn parse(r#type: Option<&str>, data: &[u8]) -> Event {
        // Try the type-hinted decode first, then the other envelope.
        let hinted_typing = matches!(r#type, Some(TYPE_TYPING));

        if hinted_typing {
            if let Ok(ev) = serde_json::from_slice::<TypingEvent>(data) {
                return Event::Typing(ev);
            }
        }

        if let Ok(msg) = serde_json::from_slice::<ChatMessage>(data) {
            return Event::Text(msg);
        }

        if !hinted_typing {
            if let Ok(ev) = serde_json::from_slice::<TypingEvent>(data) {
                return Event::Typing(ev);
            }
        }

        Event::Unknown(lossy(data))
    }
}

fn lossy(data: &[u8]) -> String {
    String::from_utf8_lossy(data).into_owned()
}

/// Render a chat line. `me` suppresses the local echo distinction so you can
/// tell your own messages apart in a busy channel.
pub fn render_message(msg: &ChatMessage, me: &str) -> String {
    if msg.sender == me {
        format!("  \x1b[2m{}\x1b[0m  {}", msg.sender, msg.text)
    } else {
        format!("  \x1b[1;36m{}\x1b[0m  {}", msg.sender, msg.text)
    }
}

/// Render a presence transition. `occupancy` is the channel count *after* the
/// transition, which is what PubNub reports.
pub fn render_presence(action: &str, uuid: &str, occupancy: usize) -> String {
    let glyph = match action {
        "join" => "→",
        "leave" | "timeout" => "←",
        _ => "·",
    };
    format!("\x1b[2m  {glyph} {uuid} {action} ({occupancy} online)\x1b[0m")
}

/// Strip a trailing newline and reject blank input. Returns `None` for lines
/// that should not be published.
pub fn sanitize_input(line: &str) -> Option<&str> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

/// Recognized slash commands. Kept tiny — enough to show command routing
/// without turning the example into an IRC client.
#[derive(Debug, PartialEq, Eq)]
pub enum Command<'a> {
    Quit,
    Who,
    Say(&'a str),
}

pub fn parse_command(input: &str) -> Command<'_> {
    match input {
        "/quit" | "/exit" => Command::Quit,
        "/who" => Command::Who,
        other => Command::Say(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(sender: &str, text: &str) -> ChatMessage {
        ChatMessage {
            sender: sender.into(),
            text: text.into(),
        }
    }

    #[test]
    fn text_message_round_trips_through_the_wire_format() {
        let original = msg("rama", "shipping it");
        let bytes = serde_json::to_vec(&original).unwrap();
        assert_eq!(Event::parse(Some(TYPE_TEXT), &bytes), Event::Text(original));
    }

    #[test]
    fn typing_event_round_trips() {
        let original = TypingEvent {
            sender: "rama".into(),
            typing: true,
        };
        let bytes = serde_json::to_vec(&original).unwrap();
        assert_eq!(
            Event::parse(Some(TYPE_TYPING), &bytes),
            Event::Typing(original)
        );
    }

    #[test]
    fn typing_events_are_not_mistaken_for_chat_text() {
        let bytes = serde_json::to_vec(&TypingEvent {
            sender: "rama".into(),
            typing: true,
        })
        .unwrap();
        match Event::parse(Some(TYPE_TYPING), &bytes) {
            Event::Typing(_) => {}
            other => panic!("typing event decoded as {other:?}"),
        }
    }

    #[test]
    fn untyped_typing_event_is_still_recognized() {
        // Regression: the `demo` keyset does not echo the message type, so a
        // typing event arrives with `type: None`. Discriminating on the type
        // alone rendered these as `Unknown` noise in the transcript.
        let bytes = serde_json::to_vec(&TypingEvent {
            sender: "rama".into(),
            typing: false,
        })
        .unwrap();
        match Event::parse(None, &bytes) {
            Event::Typing(ev) => {
                assert_eq!(ev.sender, "rama");
                assert!(!ev.typing);
            }
            other => panic!("untyped typing event decoded as {other:?}"),
        }
    }

    #[test]
    fn untyped_chat_envelope_still_decodes() {
        // Other SDKs publish without setting `type`; the envelope shape is
        // enough to recover the message.
        let bytes = serde_json::to_vec(&msg("swift-client", "hi")).unwrap();
        assert_eq!(
            Event::parse(None, &bytes),
            Event::Text(msg("swift-client", "hi"))
        );
    }

    #[test]
    fn foreign_payloads_are_surfaced_not_dropped() {
        let bytes = br#"{"some":"other app"}"#;
        match Event::parse(None, bytes) {
            Event::Unknown(raw) => assert!(raw.contains("other app")),
            other => panic!("expected Unknown, got {other:?}"),
        }
    }

    #[test]
    fn malformed_typing_payload_falls_back_to_unknown() {
        match Event::parse(Some(TYPE_TYPING), b"not json") {
            Event::Unknown(raw) => assert_eq!(raw, "not json"),
            other => panic!("expected Unknown, got {other:?}"),
        }
    }

    #[test]
    fn invalid_utf8_does_not_panic() {
        match Event::parse(None, &[0xff, 0xfe, 0xfd]) {
            Event::Unknown(_) => {}
            other => panic!("expected Unknown, got {other:?}"),
        }
    }

    #[test]
    fn own_messages_render_differently_from_others() {
        let mine = render_message(&msg("me", "hello"), "me");
        let theirs = render_message(&msg("you", "hello"), "me");
        assert_ne!(mine, theirs);
        assert!(mine.contains("hello") && theirs.contains("hello"));
    }

    #[test]
    fn presence_renders_direction_per_action() {
        assert!(render_presence("join", "rama", 3).contains('→'));
        assert!(render_presence("leave", "rama", 2).contains('←'));
        assert!(render_presence("timeout", "rama", 2).contains('←'));
        assert!(render_presence("interval", "rama", 2).contains('·'));
    }

    #[test]
    fn presence_includes_occupancy_and_user() {
        let line = render_presence("join", "rama", 7);
        assert!(line.contains("rama"));
        assert!(line.contains("7 online"));
    }

    #[test]
    fn blank_input_is_not_published() {
        assert_eq!(sanitize_input(""), None);
        assert_eq!(sanitize_input("   \n"), None);
        assert_eq!(sanitize_input("\t"), None);
    }

    #[test]
    fn input_is_trimmed() {
        assert_eq!(sanitize_input("  hello \n"), Some("hello"));
    }

    #[test]
    fn slash_commands_are_routed() {
        assert_eq!(parse_command("/quit"), Command::Quit);
        assert_eq!(parse_command("/exit"), Command::Quit);
        assert_eq!(parse_command("/who"), Command::Who);
        assert_eq!(parse_command("hello"), Command::Say("hello"));
    }

    #[test]
    fn unknown_slash_input_is_sent_as_text() {
        // Better to publish it than to swallow it with an error.
        assert_eq!(parse_command("/shrug"), Command::Say("/shrug"));
    }
}
