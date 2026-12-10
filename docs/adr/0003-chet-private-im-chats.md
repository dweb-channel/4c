# Private IM Chats to Chet

Status: accepted for this fork on December 10, 2026. It changes a rule set when Group members were first allowed to message Chet (commit fd9cc82d5), which kept IM away from Chet entirely.

Chet is becoming the user's personal assistant, and the user reaches it from a phone through DingTalk. A private chat with a Group's bot can therefore be switched from its Group to Chet. The switch reuses the Group's existing IM pairing, authorization, session and outbound delivery instead of adding an instance-level bot with its own setup.

The boundaries are deliberately narrow:

- Only a direct chat whose one person is known can be switched. That person is fixed as the owner when the route is set, and only the owner's messages reach Chet. Group chats keep their Group route, so nothing said in a shared chat reaches Chet's session.
- `/send @actor <message>` in a switched chat still reaches the Group.
- `@chet` from IM in a Group is still refused, and unattended copies still exclude IM.

The message text is stored in Chet history as an `im_input` record, since no Group ledger holds it. One provider delivery is identified by platform, robot and message ID, so redeliveries and a robot bound in several Groups register it once. The IM adapter acknowledges DingTalk only after that write. A single Web owner hands waiting inputs to Chet after a durable `im_dispatch` claim, and keeps them waiting while the Runtime cannot start. The answer is returned by the host, not by a model tool: the IM worker of the Group that received the message sends it to that private chat, then records one `im_delivery`.

Older builds read a history containing the new record kinds as corrupt. That is accepted for this fork; a downgrade requires removing those records.

Out of scope for this first version: streaming AI cards, a stop control, passing attachments to Chet, other IM platforms, and approvals from IM.

## Version 2 (December 10, 2026)

The second version adds four things to a switched DingTalk chat. The durable facts stay the same: `im_input`, `im_dispatch`, the result or not-started fact, and one `im_delivery`. Everything added here is either a projection of those facts or volatile.

- **Streaming card.** While Chet answers an IM input, the Group's DingTalk worker shows the answer in an AI card, reusing the Group path's card streamer. The Web reads Chet's lifecycle deltas for the turn holding that input, turns them into growing snapshots, and hands them to the worker. Partial text is never stored. When the result arrives, the worker finalizes the card with the result's text and records the `im_delivery`. If no card was started, or the card fails, the final text is sent as an ordinary message, as in the first version. A Web restart mid-answer leaves that card unfinished; the delivery then goes out as text, and nothing is replayed.
- **Stop.** The owner's `/stop` stops only that chat's work and answers once. Chet's current turn is cancelled only when it holds nothing but this chat's inputs; a turn shared with other work is left running and the reply says so. The cancel targets that exact turn and does not drain Chet's queue, so the user's own Web input and Group inputs keep their places. This needs a new turn-scoped cancel, because the Web's existing cancel acts on whatever is current and drains the queue. The chat's input waiting in Chet's queue is withdrawn when the Runtime allows it; one claimed but not yet submitted is stopped by a per-chat mark checked before submission; unclaimed ones are settled as not started with reason `cancelled`. Those inputs need no message of their own: their delivery is recorded as covered by the `/stop` reply. A stopped answer says so in the chat instead of reporting a failure.
- **Attachments.** The owner's images and files are downloaded before the `im_input` write, with the Group path's downloader and limits, into the receiving Group's blob store. The input lists them, and Chet's prompt gives each file's local path, name and type as data. A failed download keeps the message and tells Chet which attachments are missing. A redelivery is identified by its message alone and keeps the first record, whatever its own downloads produced. Chet reads the files with its own tools; no new upload channel to the Runtime is added.
- **Not-ready notice.** When an IM input is waiting because Chet cannot start and Chet's status reports a start problem, the chat receives one short text naming the reason and what to do. It is sent at most once per chat and problem code per hour; a successful start resets that, and a Web restart may send one more. The input itself still waits, as before.

- **Trust confirmation.** If Claude refuses Chet's workspace as untrusted, the Chet panel opens the configured Claude in that workspace, as the Voice Secretary already does, so the user accepts the prompt once on the computer and waiting inputs then start. CCCC never writes the trust decision itself; the user chose this over writing `~/.claude.json`, which the IPC standard forbids and which could race a running Claude rewriting the same file.

Still out of scope: other IM platforms, approvals from IM, a stop button inside the card, and Chet sending files back to IM.
