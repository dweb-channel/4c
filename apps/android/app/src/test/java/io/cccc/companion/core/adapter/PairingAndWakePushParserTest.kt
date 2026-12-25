package io.cccc.companion.core.adapter

import io.cccc.companion.core.model.DeviceScope
import io.cccc.companion.core.model.PushWakeEventKind
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.Instant

class PairingAndWakePushParserTest {

    @Test
    fun parsesValidPairingUriAndRejectsExpiredPayload() {
        val now = Instant.parse("2026-12-25T12:00:00Z")
        val validUri = "cccc://pair?host_id=mac_01&label=Studio" +
            "&pairing_id=p1&pairing_code=123456" +
            "&base_url=http://192.168.1.10:8848" +
            "&scopes=read,approve&expires_at=2026-12-25T12:10:00Z"

        val parsed = PairingPayloadParser.parse(validUri, now).getOrThrow()
        assertEquals("mac_01", parsed.hostId)
        assertEquals("Studio", parsed.label)
        assertEquals(listOf(DeviceScope.READ, DeviceScope.APPROVE), parsed.scopes)

        val expiredUri = validUri.replace("12:10:00Z", "11:55:00Z")
        val expiredResult = PairingPayloadParser.parse(expiredUri, now)
        assertTrue(expiredResult.isFailure)

        // 对齐 Issue #22 后端 qr_payload 精确 JSON（可能不含 base_url，由用户补充）
        val backendQrJson = """
            {"v":1,"host_id":"mac_studio","host_public_key":"pk_base64","pairing_id":"pair_1","pairing_code":"998877","expires_at":"2026-12-25T12:10:00Z"}
        """.trimIndent()
        val parsedJson = PairingPayloadParser.parse(backendQrJson, now).getOrThrow()
        assertEquals("mac_studio", parsedJson.hostId)
        assertEquals("pair_1", parsedJson.pairingId)
        assertEquals("998877", parsedJson.pairingCode)
    }

    @Test
    fun wakePushRejectsAnyMessageBodyFields() {
        val valid = WakePushPayloadParser.parseMap(
            mapOf("host_id" to "mac_01", "event_kind" to "waiting_approval")
        ).getOrThrow()
        assertEquals("mac_01", valid.hostId)
        assertEquals(PushWakeEventKind.WAITING_APPROVAL, valid.eventKind)

        val leakedBody = WakePushPayloadParser.parseMap(
            mapOf(
                "host_id" to "mac_01",
                "event_kind" to "waiting_reply",
                "body" to "never-allowed-in-push"
            )
        )
        assertTrue(leakedBody.isFailure)
    }
}
