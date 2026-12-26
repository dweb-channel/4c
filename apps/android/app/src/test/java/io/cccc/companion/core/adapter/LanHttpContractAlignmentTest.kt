package io.cccc.companion.core.adapter

import io.cccc.companion.core.model.OfflineAction
import io.cccc.companion.core.model.OfflineActionKind
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class LanHttpContractAlignmentTest {

    private val transport = LanHttpTransport(InMemoryTokenStore())

    @Test
    fun actionRoutingMatchesIssue22BackendEndpointsAndPayloads() {
        val approve = OfflineAction(
            idempotencyKey = "k_appr",
            hostId = "h1",
            groupId = "g1",
            actorId = "claude-1",
            itemKey = "item_1",
            kind = OfflineActionKind.APPROVE,
            actionPayload = buildJsonObject {
                put("generation", "gen-uuid-3")
                put("request_id", "req_9")
                put("interaction_kind", "permission")
            },
            createdAt = "2026-12-25T12:00:00Z"
        )
        val (apprPath, apprBodyRaw) = transport.buildActionRequest(approve)
        assertEquals("/api/v1/groups/g1/actors/claude-1/headless/control", apprPath)
        val apprBody = Json.parseToJsonElement(apprBodyRaw).jsonObject
        assertEquals("gen-uuid-3", apprBody["generation"]?.jsonPrimitive?.content)
        assertTrue(apprBody["generation"]?.jsonPrimitive?.isString == true)
        assertEquals("permission", apprBody["action"]?.jsonPrimitive?.content)
        assertEquals("req_9", apprBody["request_id"]?.jsonPrimitive?.content)
        assertEquals("true", apprBody["allow"]?.jsonPrimitive?.content)
        assertEquals("k_appr", apprBody["idempotency_key"]?.jsonPrimitive?.content)

        val selectOpt = OfflineAction(
            idempotencyKey = "k_opt",
            hostId = "h1",
            groupId = "g1",
            actorId = "design",
            itemKey = "item_2",
            kind = OfflineActionKind.SELECT_OPTION,
            optionId = "A",
            actionPayload = buildJsonObject { put("source_event_id", "evt_42") },
            createdAt = "2026-12-25T12:01:00Z"
        )
        val (optPath, optBodyRaw) = transport.buildActionRequest(selectOpt)
        assertEquals("/api/v1/groups/g1/messages/evt_42/reply-request/answer", optPath)
        val optBody = Json.parseToJsonElement(optBodyRaw).jsonObject
        assertEquals("k_opt", optBody["idempotency_key"]?.jsonPrimitive?.content)
        assertEquals("A", optBody["answer"]?.jsonObject?.get("option_id")?.jsonPrimitive?.content)

        val reply = OfflineAction(
            idempotencyKey = "k_rep",
            hostId = "h1",
            groupId = "g1",
            actorId = "dev",
            itemKey = "item_3",
            kind = OfflineActionKind.REPLY,
            text = "继续",
            actionPayload = buildJsonObject { put("source_event_id", "evt_55") },
            createdAt = "2026-12-25T12:02:00Z"
        )
        val (repPath, repBodyRaw) = transport.buildActionRequest(reply)
        assertEquals("/api/v1/groups/g1/reply", repPath)
        val repBody = Json.parseToJsonElement(repBodyRaw).jsonObject
        assertEquals("evt_55", repBody["reply_to"]?.jsonPrimitive?.content)
        assertEquals("dev", repBody["to"]?.jsonArray?.first()?.jsonPrimitive?.content)

        val sendWithoutReplyTo = reply.copy(actionPayload = JsonObject(emptyMap()), resolutionEventId = null)
        assertEquals("/api/v1/groups/g1/send", transport.buildActionRequest(sendWithoutReplyTo).first)

        val markRead = OfflineAction(
            idempotencyKey = "k_read",
            hostId = "h1",
            groupId = "g1",
            actorId = "tauri",
            itemKey = "item_4",
            kind = OfflineActionKind.ACKNOWLEDGE,
            actionPayload = buildJsonObject { put("event_id", "evt_done_1") },
            createdAt = "2026-12-25T12:03:00Z"
        )
        val (readPath, readBodyRaw) = transport.buildActionRequest(markRead)
        assertEquals("/api/v1/groups/g1/inbox/user/read", readPath)
        assertEquals(
            "evt_done_1",
            Json.parseToJsonElement(readBodyRaw).jsonObject["event_id"]?.jsonPrimitive?.content
        )
    }

    @Test
    fun distinguishes401RevokedFrom403ScopeDeniedAndParsesLedgerTailEnvelope() {
        assertTrue(transport.classifyHttpError("h1", 401, """{"error":"unauthorized"}""") is HostRevokedException)
        assertTrue(transport.classifyHttpError("h1", 403, """{"error":"device_revoked"}""") is HostRevokedException)
        assertTrue(transport.classifyHttpError("h1", 403, """{"error":"scope_denied"}""") is HostPermissionDeniedException)

        val tailJson = """
            {
              "ok": true,
              "result": {
                "events": [
                  {"id":"e1","kind":"system.notice","ts":"2026-12-25T12:00:00Z","by":"sys","data":{"text":"skip"}},
                  {"id":"e2","kind":"chat.message","ts":"2026-12-25T12:01:00Z","by":"claude-1","data":{"text":"hello"}},
                  {"id":"e3","kind":"chat.message","ts":"2026-12-25T12:02:00Z","by":"user","data":{"text":"ok"}}
                ]
              }
            }
        """.trimIndent()
        val messages = transport.parseLedgerTailMessages(tailJson)
        assertEquals(2, messages.size)
        assertEquals("claude-1", messages[0].sender)
        assertEquals("hello", messages[0].content)
        assertTrue(messages[1].isUser)
    }
}
