//! A real-time terminal chat on the PubNub Rust SDK.
//!
//! Two concurrent halves:
//!   * a subscribe stream that renders messages and presence as they arrive
//!   * a stdin reader that publishes what you type
//!
//! Run two terminals against the same channel and they talk to each other.

mod chat;
mod config;

use std::env;
use std::process::ExitCode;

use futures::StreamExt;
use pubnub::subscribe::{EventEmitter, EventSubscriber, SubscriptionOptions, SubscriptionParams};
use pubnub::{
    dx::subscribe::{Presence, Update},
    Keyset, PubNubClientBuilder,
};
use tokio::io::{AsyncBufReadExt, BufReader};

use chat::{ChatMessage, Command, Event, TypingEvent, TYPE_TEXT, TYPE_TYPING};
use config::{Config, ConfigError};

#[tokio::main]
async fn main() -> ExitCode {
    let cfg = match config::resolve(
        env::args().skip(1),
        |k| env::var(k).ok(),
        &random_guest_id(),
    ) {
        Ok(cfg) => cfg,
        Err(ConfigError::Help) => {
            print!("{}", config::USAGE);
            return ExitCode::SUCCESS;
        }
        Err(err) => {
            eprintln!("error: {err}\n\n{}", config::USAGE);
            return ExitCode::FAILURE;
        }
    };

    match run(cfg).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

async fn run(cfg: Config) -> Result<(), Box<dyn std::error::Error>> {
    let client = PubNubClientBuilder::with_reqwest_transport()
        .with_keyset(Keyset {
            subscribe_key: cfg.subscribe_key.clone(),
            publish_key: Some(cfg.publish_key.clone()),
            secret_key: None,
        })
        .with_user_id(cfg.user_id.clone())
        // Presence heartbeats: without these, join/leave events never fire.
        .with_heartbeat_value(60)
        .with_heartbeat_interval(30)
        .build()?;

    banner(&cfg);

    let subscription = client.subscription(SubscriptionParams {
        channels: Some(&[cfg.channel.as_str()]),
        channel_groups: None,
        options: Some(vec![SubscriptionOptions::ReceivePresenceEvents]),
    });
    subscription.subscribe();

    // Surface connection state — a real-time app that silently stops
    // delivering is worse than one that says it disconnected.
    let status = tokio::spawn(client.status_stream().for_each(|status| async move {
        eprintln!("\x1b[2m  · {status:?}\x1b[0m");
    }));

    // Render inbound traffic.
    let me = cfg.user_id.clone();
    let reader = tokio::spawn(subscription.stream().for_each(move |update| {
        let me = me.clone();
        async move {
            render(update, &me);
        }
    }));

    // Publish what the user types, until EOF, /quit, or Ctrl-C.
    let typed = tokio::select! {
        result = publish_loop(&client, &cfg) => result,
        _ = tokio::signal::ctrl_c() => Ok(()),
    };

    reader.abort();
    status.abort();
    subscription.unsubscribe();
    client.disconnect();
    println!("\n\x1b[2m  left #{}\x1b[0m", cfg.channel);

    typed
}

/// Read stdin lines and publish each one to the channel.
async fn publish_loop(
    client: &pubnub::PubNubClient,
    cfg: &Config,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut lines = BufReader::new(tokio::io::stdin()).lines();

    while let Some(line) = lines.next_line().await? {
        let Some(input) = chat::sanitize_input(&line) else {
            continue;
        };

        match chat::parse_command(input) {
            Command::Quit => break,
            Command::Who => {
                who(client, cfg).await?;
            }
            Command::Say(text) => {
                // Clear the typing indicator we may have set, then send.
                send_typing(client, cfg, false).await;

                let payload = ChatMessage {
                    sender: cfg.user_id.clone(),
                    text: text.to_string(),
                };
                if let Err(err) = client
                    .publish_message(payload)
                    .channel(cfg.channel.clone())
                    .r#type(TYPE_TEXT)
                    .store(true)
                    .execute()
                    .await
                {
                    // A failed publish must not kill the session — the channel
                    // may just be rate-limited on the shared demo keyset.
                    eprintln!("\x1b[31m  publish failed: {err}\x1b[0m");
                }
            }
        }
    }

    Ok(())
}

/// Announce (or retract) a typing indicator. Best-effort: never fails the turn.
async fn send_typing(client: &pubnub::PubNubClient, cfg: &Config, typing: bool) {
    let payload = TypingEvent {
        sender: cfg.user_id.clone(),
        typing,
    };
    let _ = client
        .publish_message(payload)
        .channel(cfg.channel.clone())
        .r#type(TYPE_TYPING)
        .store(false)
        .execute()
        .await;
}

/// `/who` — list current channel occupants via the presence API.
async fn who(
    client: &pubnub::PubNubClient,
    cfg: &Config,
) -> Result<(), Box<dyn std::error::Error>> {
    let now = client
        .here_now()
        .channels(vec![cfg.channel.clone()])
        .include_user_id(true)
        .execute()
        .await?;

    for channel in now.iter() {
        println!(
            "\x1b[2m  #{} — {} online\x1b[0m",
            channel.name, channel.occupancy
        );
        for occupant in &channel.occupants {
            let marker = if occupant.user_id == cfg.user_id {
                " (you)"
            } else {
                ""
            };
            println!("\x1b[2m    · {}{}\x1b[0m", occupant.user_id, marker);
        }
    }

    Ok(())
}

fn render(update: Update, me: &str) {
    match update {
        Update::Message(message) | Update::Signal(message) => {
            match Event::parse(message.r#type.as_deref(), &message.data) {
                Event::Text(msg) => println!("{}", chat::render_message(&msg, me)),
                Event::Typing(ev) if ev.sender != me => {
                    if ev.typing {
                        println!("\x1b[2m  {} is typing…\x1b[0m", ev.sender);
                    }
                }
                Event::Typing(_) => {}
                Event::Unknown(raw) => println!("\x1b[2m  ? {raw}\x1b[0m"),
            }
        }
        Update::Presence(presence) => {
            let (action, uuid, occupancy) = match presence {
                Presence::Join {
                    uuid, occupancy, ..
                } => ("join", uuid, occupancy),
                Presence::Leave {
                    uuid, occupancy, ..
                } => ("leave", uuid, occupancy),
                Presence::Timeout {
                    uuid, occupancy, ..
                } => ("timeout", uuid, occupancy),
                Presence::Interval { .. } | Presence::StateChange { .. } => return,
            };
            if uuid != me {
                println!("{}", chat::render_presence(action, &uuid, occupancy));
            }
        }
        // App Context, message actions, and file events are out of scope here.
        _ => {}
    }
}

fn banner(cfg: &Config) {
    println!(
        "\x1b[1m  #{}\x1b[0m  as \x1b[1m{}\x1b[0m",
        cfg.channel, cfg.user_id
    );
    if cfg.is_demo() {
        println!(
            "\x1b[33m  using PubNub's public `demo` keyset — anyone can read this channel.\x1b[0m"
        );
        println!("\x1b[2m  set PUBNUB_PUBLISH_KEY / PUBNUB_SUBSCRIBE_KEY for your own.\x1b[0m");
    }
    println!("\x1b[2m  type to send · /who lists occupants · /quit exits\x1b[0m\n");
}

/// A stable-enough per-process id without pulling in a uuid dependency.
fn random_guest_id() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    format!("guest-{:04}", nanos % 10_000)
}
