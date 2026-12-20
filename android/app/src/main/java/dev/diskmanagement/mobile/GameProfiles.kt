package dev.diskmanagement.mobile

import org.json.JSONObject

// These values are advice only; games must expose their own graphics controls.
internal data class GameProfile(
    val name: String = "Default", val fps: Int = 60, val scalePercent: Int = 100,
    val texture: String = "Medium", val shadow: String = "Medium", val effects: String = "Medium",
    val options: Map<String, String> = emptyMap()
) {
    fun valid(): Boolean = name.isNotBlank() && name.length <= 80 && fps in 15..240 &&
        scalePercent in 25..100 && texture != "Off" && listOf(texture, shadow, effects).all { it in levels } &&
        options.all { (key, value) -> graphics[key]?.contains(value) == true }

    fun json(): JSONObject = JSONObject().put("name", name).put("fps", fps)
        .put("scalePercent", scalePercent).put("texture", texture).put("shadow", shadow).put("effects", effects)
        .put("options", JSONObject(options))

    companion object {
        val levels = listOf("Off", "Low", "Medium", "High", "Ultra")
        private val toggle = listOf("Off", "On")
        val graphics = linkedMapOf(
            "View distance" to levels.drop(1), "Foliage" to levels, "Post processing" to levels,
            "Anti-aliasing" to listOf("Off", "FXAA", "TAA", "MSAA"),
            "Anisotropic filtering" to listOf("Off", "2x", "4x", "8x", "16x"),
            "Motion blur" to toggle, "Bloom" to toggle, "Ambient occlusion" to toggle,
            "Reflections" to levels, "Dynamic resolution" to toggle, "Upscaling" to toggle,
            "Frame pacing" to toggle, "Renderer" to listOf("Vulkan", "OpenGL"),
            "Refresh rate" to listOf("60 Hz", "90 Hz", "120 Hz", "144 Hz"),
            "LOD bias" to listOf("-1", "0", "+1", "+2"), "Shadow distance" to levels
        )
        fun presets(name: String): Map<String, GameProfile> {
            val light = GameProfile(name, 30, 70, "Low", "Off", "Low", graphics.filterKeys {
                it !in setOf("Renderer", "Refresh rate", "LOD bias", "Frame pacing", "Upscaling", "Dynamic resolution")
            }.mapValues { it.value.first() })
            return linkedMapOf("Potato" to light.copy(scalePercent = 50), "Ultra Lite" to light.copy(scalePercent = 60),
                "Battery" to light, "Smooth" to light.copy(fps = 60), "Competitive" to light.copy(fps = 90, scalePercent = 85),
                "Balanced" to GameProfile(name), "Quality" to GameProfile(name, 60, 100, "High", "High", "High"))
        }
        fun parse(json: JSONObject): GameProfile {
            require(json.has("name") && json.has("fps") && json.has("scalePercent") &&
                json.has("texture") && json.has("shadow") && json.has("effects"))
            val name = json.get("name") as? String ?: error("Invalid name")
            val fps = json.get("fps") as? Int ?: error("Invalid FPS")
            val scale = json.get("scalePercent") as? Int ?: error("Invalid resolution")
            val texture = json.get("texture") as? String ?: error("Invalid texture")
            val shadow = json.get("shadow") as? String ?: error("Invalid shadow")
            val effects = json.get("effects") as? String ?: error("Invalid effects")
            val extra = if (json.has("options")) json.getJSONObject("options") else JSONObject()
            val options = extra.keys().asSequence().associateWith { extra.get(it) as String }
            return GameProfile(name, fps, scale, texture, shadow, effects, options).also { require(it.valid()) }
        }
    }
}
