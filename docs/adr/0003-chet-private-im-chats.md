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
