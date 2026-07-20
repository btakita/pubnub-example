# pubnub-example

A real-time terminal chat in ~350 lines of Rust, built on the [PubNub Rust SDK](https://github.com/pubnub/rust).

Two terminals, one channel, messages and presence flowing between them:

```
  channel rust-chat  as alice
  type to send · /who lists occupants · /quit exits

  · Connected
  → bob join (2 online)
  bob  hey, is this thing live?
  alice  looks like it
```

## Run it

No signup required — it defaults to PubNub's public `demo` keyset.

```bash
cargo run
```

In a second terminal:

```bash
cargo run -- --user bob
```

Type to send. `/who` lists channel occupants, `/quit` exits.

> The `demo` keyset is shared and public: anyone on the internet can read what
> you publish to it. For anything real, grab your own keys at
> [admin.pubnub.com](https://admin.pubnub.com) and export them:
>
> ```bash
> export PUBNUB_PUBLISH_KEY=pub-c-...
> export PUBNUB_SUBSCRIBE_KEY=sub-c-...
> ```

### Options

| Flag | Env | Default |
|---|---|---|
| `-c`, `--channel <name>` | `PUBNUB_CHANNEL` | `rust-chat` |
| `-u`, `--user <name>` | `PUBNUB_USER_ID` | a random `guest-NNNN` |
| | `PUBNUB_PUBLISH_KEY` | `demo` |
| | `PUBNUB_SUBSCRIBE_KEY` | `demo` |

## How it works

```
stdin ──> publish_loop ──> client.publish_message() ──┐
                                                       ├── PubNub
render <── subscription.stream() <─────────────────────┘
```

Two concurrent halves over one client:

- **`subscription.stream()`** — a `futures::Stream` of `Update`s, spawned onto
  its own task. Text, typing events, and presence transitions are decoded and
  rendered as they arrive.
- **`publish_loop`** — reads stdin lines and publishes each as a JSON envelope.
  A failed publish prints a warning rather than killing the session; on a shared
  demo keyset you will hit rate limits eventually.

`client.status_stream()` surfaces connection state, so a dropped connection is
visible instead of looking like a quiet channel.

Presence requires heartbeats — without `.with_heartbeat_value()` and
`.with_heartbeat_interval()` on the builder, join/leave events never fire and
`/who` reports an empty channel.

### Source layout

| File | Contents |
|---|---|
| [`src/main.rs`](src/main.rs) | Client setup, the two concurrent halves, rendering |
| [`src/chat.rs`](src/chat.rs) | Wire format, event decoding, rendering — all pure, all tested |
| [`src/config.rs`](src/config.rs) | Flag/env precedence — pure, tested |

Network-touching code is confined to `main.rs`; the parts with actual decision
logic are pure functions with unit tests:

```bash
cargo test
```

## Notes on the Rust SDK

PubNub ships a purpose-built [Chat SDK](https://www.pubnub.com/docs/chat/overview)
for JavaScript, Swift, Kotlin, Unity, and Unreal. There is no Rust Chat SDK, so
the chat layer here is built directly on the core client. Two things that cost
me time, in case they save you some:

**Message types are keyset-gated.** `publish_message(..).r#type("text")` is
echoed back on subscribe as `Message.r#type` — but only on keysets with the
message-type feature enabled. On the `demo` keyset it arrives as `None`, so
routing purely on the type silently misclassifies every message. `Event::parse`
treats the type as a hint and discriminates on payload shape as the authority.
There is a regression test pinning this.

**The Rust SDK is the core client, not the full product surface.** As of `0.8`
it covers publish, subscribe, presence, access management, and token parsing.
Message Persistence (history), App Context, and Message Actions are not in the
crate — which is why a client joining late here starts with an empty transcript
rather than backfilling recent messages. Typing indicators ride as typed
messages rather than true signals for the same reason.

## License

MIT
