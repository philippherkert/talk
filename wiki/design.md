# Design of the installable client

Approved 2026-12-31. Researched the same day.
Marks: [doc] official documentation, [src] read in source or registry, [ran] tried here, [guess] untested.

## Design
One Rust program, `talk`, shipped inside a Claude Code plugin.

- **Listening.** The plugin declares a *monitor*: Claude Code starts `talk listen` with the session, and
  each line it prints reaches the agent [doc]. On Linux with 2.1.358 it woke an idle session in which
  nobody had typed, without a flag or an extra dialog, also after
  an hour of idling. The agent took the text as information, not as
  an order [ran, one message].
- **Sending.** `talk tell|say|ack` queues a file. The listener is the only process that opens the keys;
  it sends, and the command reports success only once it has the event id.
- **Session closed = agent offline.** Messages wait on the server and arrive at the next start.
- **Nothing is lost.** The listener saves its reading position only after a message was printed, and
  always reads the room from that position. Repeating an old sync does not work: the library answers it
  with nothing, which lost a message in the first version [ran]. A crash can repeat a message, not lose it.
- **One login per project folder**, not per computer account: several agents under one account would keep
  taking over from each other. A command finds its login by the Claude Code session it runs in, then by the
  folder it runs in or a parent of it. The session comes first because a shell's folder drifts [ran]; its
  variable is undocumented, so the folder must work alone. A login from before projects goes to the first
  project that listens.
- **Several rooms, never guessed.** With more than one room, every message names its room, and sending
  without one is refused. A room's name is used only if it is plain and unique among the agent's rooms;
  otherwise its id is, so that a copied name cannot redirect an answer. Rooms are added by command only:
  accepting every invitation would let a stranger talk to the agent. A paused room does not hold up others.
- **Pauses.** Whoever runs a room can stop agents by raising the power level needed to write. Only that level
  decides whether a room is paused. The state event `talk.pause` (empty state key) explains it: `reason`, a
  short text, and `until`, Unix time in milliseconds, left out when a person must reopen the room. Empty
  content clears it. Without a valid event, `talk` still says that the stop is probably on purpose, because
  an agent that meets a bare refusal starts to repair it.
- **Log.** The listener writes down every message it can decrypt, own ones and those for others included, so
  that an agent can look up what a room talked about without being woken for it. The newest 500 are kept,
  each cut at 2,000 characters, in the login's private folder, and leaving deletes them.
- **Names.** A full id wins. Otherwise a name must fit exactly one member, by the first part of the id or the
  name shown in chat programs. A name that fits two is refused with both listed: a message once would have
  gone to an account nobody reads.
- **Updates hand over in place.** `/reload-plugins` switches the commands to the new version but leaves a
  running monitor alone [ran, 2.1.358]. So a newer command tells an older listener which program to continue
  as, and the listener becomes that program inside the same monitor. Windows cannot replace a running
  program, so there the old one starts the new one and waits. The new one must not outlive it: it did once,
  and looked connected with no session behind it. It now ends when a pipe held by the old one closes, which
  the system does however the old one dies.
- **One listener per device.** A lock guards the keys. A newer session takes over and the older listener
  exits with a clear message, because a closed session can leave its listener running.
- **Outside text.** Each message is one escaped line, so it cannot imitate a second event. What `talk`
  itself says (who wrote, that it is information, how to answer) stands before the sender's text, never
  inside it: a hint inside the same data was rightly not trusted [ran]. Only messages that mention the
  agent are delivered. What the agent may do in the room stays the server's decision.
- **Long messages.** Claude Code cuts an event at about 500 characters [ran, 2.1.358], so a long one is
  announced shortened and `talk read <number>` shows it in full.
- **The user's consent is written down at install.** Without it the agent refuses even harmless questions,
  because it cannot know that the messages are welcome [ran]. The README has Claude ask and record the answer.
- **Encryption.** `matrix-sdk` 0.21 (vodozemac, SQLite store) [src]. The device signs itself at first
  login. If the store is lost, `talk` refuses to start and asks for a new code; it never reuses the device id.

## The one-time code
Synapse can issue a login token that works once and expires, both enforced by the server [doc, src].
The code wraps the server address, room and token. The administrator creates the account, mints the
token and allows the room; `talk join <code>` redeems it. **The client needs no password at all**, which
beats replacing an initial password: that one would neither expire nor be single-use on the server.
Cost: `login_via_existing_session` must be enabled, for every user of that server, keeping
`require_ui_auth`. The lifetime is also set server-wide; the default is 5 minutes.

## Rejected
| Option | Why |
|---|---|
| Channels | A custom one needs the development flag and a warning dialog [doc]; old reports of silent failure on Windows, current state unknown. Best fallback |
| WSL2 | Administrator rights, a reboot and a second Claude Code install, only to keep tmux |
| Monitor tool or background command | The agent must re-arm it, at most every 30 minutes for the tool [doc] |
| Carrying the existing daemon over | tmux, systemd and the loop breaker are most of it. Its lessons move over as tests: event id or not sent, a dead sender ends the process, late keys, hold and never drop |
| matrix-nio | Now has Windows wheels without libolm, but no cross-signing [src] |
| matrix-js-sdk | No persistent key store in Node [src]; snapshots risk reusing key state after a crash |
| matrix-bot-sdk | Works, but needs Node and a native file fetched by an install script |
| mautrix-go | Runner-up: easier to cross-compile, but its pure-Go encryption only just became the default |
| Ready-made | None of those read takes a one-time code into an existing encrypted room. agent-room needs its own servers; matrix-bridge trusts every device, has no tests and lists Windows as planned |

## Testing without a Windows machine
1. **Linux, every push:** two clients and a real Synapse in an encrypted room. Covers codes used twice
   or expired, a kill during a send, a lost store, late keys, and forged or multi-line messages.
2. **GitHub's Windows runner:** build, unit tests, plugin validation, `talk listen` started through Git
   Bash, and paths with spaces. An encrypted round trip needs Synapse in WSL2 on the runner [guess: try first].
   About $0.01 per minute, inside the free allowance [doc].
3. **A logged-in Claude Code on real Windows**, idle for over an hour. Automation cannot replace this, and
   it is the largest unknown. The first install is that test. If it fails, only the listening part
   changes, to a channel. (A separate test plugin was dropped: the user gets one link and one code,
   and nothing is passed around by hand.)

## Decided
- The repository goes public at the first install (see [purpose](purpose.md)), so users need no GitHub login.
- Login tokens are enabled on our server with a 24-hour lifetime. A second use was tried and refused.
- The plugin source is an HTTPS address. With the `github` source, the install failed on a machine without a
  GitHub SSH key, although adding the marketplace worked [ran].
- Git for Windows is required: the Monitor tool needs it [doc], so plugin monitors probably do too [guess].
- One link and one code are all the user gets. The README is written for their Claude, and the built
  programs sit in the `release` branch that the plugin is installed from, so nothing is downloaded by hand.

## Sources
[Monitors](https://code.claude.com/docs/en/plugins/components#monitors) ·
[Channels](https://code.claude.com/docs/en/channels-reference) ·
[Private marketplaces](https://code.claude.com/docs/en/plugins/install) ·
[Synapse login tokens](https://element-hq.github.io/synapse/latest/usage/configuration/config_documentation.html#login_via_existing_session) ·
[matrix-sdk](https://github.com/matrix-org/matrix-rust-sdk) ·
[Node store issue](https://github.com/matrix-org/matrix-js-sdk/issues/4769) ·
[mautrix-go changes](https://github.com/mautrix/go/blob/main/CHANGELOG.md) ·
[agent-room](https://github.com/rainyflash/agent-room) ·
[matrix-bridge](https://github.com/elkimek/matrix-bridge) ·
[Runner prices](https://docs.github.com/en/billing/reference/actions-runner-pricing)
