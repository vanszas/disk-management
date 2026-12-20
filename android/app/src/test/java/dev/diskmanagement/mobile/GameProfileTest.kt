package dev.diskmanagement.mobile

import org.junit.Assert.*
import org.junit.Test

class GameProfileTest {
    @Test fun defaultsAndBoundaries() {
        assertTrue(GameProfile().valid())
        assertTrue(GameProfile(fps = 15, scalePercent = 25).valid())
        assertTrue(GameProfile(fps = 240, scalePercent = 100).valid())
        assertFalse(GameProfile(fps = 14).valid())
        assertFalse(GameProfile(fps = 241).valid())
        assertFalse(GameProfile(scalePercent = 101).valid())
        assertFalse(GameProfile(scalePercent = 24).valid())
    }

    @Test fun rejectsInvalidNamesAndLevels() {
        assertFalse(GameProfile(name = " ").valid())
        assertFalse(GameProfile(name = "x".repeat(81)).valid())
        assertFalse(GameProfile(texture = "Off").valid())
        assertFalse(GameProfile(options = mapOf("Bloom" to "High")).valid())
        assertFalse(GameProfile(options = mapOf("unknown" to "On")).valid())
        assertFalse(GameProfile(shadow = "").valid())
        assertFalse(GameProfile(effects = "High ").valid())
    }
    @Test fun presetsRoundTrip() {
        GameProfile.presets("Offline").values.forEach {
            assertEquals(it, GameProfile.parse(org.json.JSONObject(it.json().toString())))
        }
    }
}
